use std::any::TypeId;
use std::env;
use std::error::Error;
use std::fmt;
use std::mem;
use std::path::PathBuf;

use crate::state::ImportRequest;
use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::OperationState;
use vmux_manifest::manifest::FeatureId;

use crate::manifest::{Store, ToolsManifest};
use crate::{
    OperationFailed, OperationFinished, OperationSpec, OperationSucceeded, ProviderBinding,
    StoreOperation, ToolOperationRouteSet, ToolProviderTarget, ToolStoreTarget, ToolTaskSet,
};

pub struct NpmToolPlugin;

impl Plugin for NpmToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::npm_inventory::NpmInventoryPlugin);
        app.add_systems(Startup, spawn)
            .add_systems(Update, route.in_set(ToolOperationRouteSet))
            .add_systems(
                Update,
                (import, read, commit, save)
                    .chain()
                    .in_set(ToolTaskSet::Start),
            )
            .add_systems(Update, drain.after(ToolTaskSet::Apply))
            .add_systems(Update, finish.after(ToolTaskSet::Apply));
    }
}

#[derive(Component)]
pub struct NpmProvider;

fn spawn(mut commands: Commands) {
    let provider = commands
        .spawn((
            ProviderBinding {
                feature: FeatureId(TypeId::of::<crate::Feature>()),
                index: 2,
            },
            NpmProvider,
        ))
        .id();
    commands.entity(provider).insert((
        crate::observation::Handler,
        crate::observation::PackageProvider,
    ));
}

fn route(
    requests: Query<
        (Entity, &OperationSpec<ImportRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<NpmProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        let path = request.value.trim();
        if path.is_empty() {
            continue;
        }
        commands
            .entity(entity)
            .insert((StoreOperation, ImportNpmManifest { path: path.into() }));
    }
}

fn finish(
    operations: Query<
        (Entity, &ImportedNpmManifest),
        (With<StoreOperation>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, output) in &operations {
        commands.entity(entity).insert((
            OperationFinished,
            OperationSucceeded(format!("imported {} NPM package(s)", output.packages)),
        ));
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ImportNpmManifest {
    pub path: PathBuf,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportedNpmManifest {
    pub packages: usize,
}

impl ImportedNpmManifest {
    #[cfg(test)]
    pub(super) fn packages(&self) -> usize {
        self.packages
    }
}

#[derive(Component)]
struct NpmPlan {
    packages: usize,
}

#[derive(Component)]
struct Importing;

fn import(
    operations: Query<
        (
            Entity,
            &ImportNpmManifest,
            &vmux_ecs::EntityTarget<Store>,
            Option<&OperationState>,
        ),
        (Without<Importing>, Without<OperationFinished>),
    >,
    stores: Query<&Store>,
    mut commands: Commands,
) {
    for (entity, _, target, state) in &operations {
        if state.is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            continue;
        }
        let Ok(store) = stores.get(Entity::from(*target)) else {
            commands.entity(entity).insert((
                OperationFinished,
                OperationFailed("tool store entity is unavailable".into()),
            ));
            continue;
        };
        commands.entity(entity).insert((
            Importing,
            store.clone(),
            vmux_ecs::OperationRetained,
            crate::storage::ReadSpec { retain_lease: true },
        ));
    }
}

fn read(
    operations: Query<
        (
            Entity,
            &ImportNpmManifest,
            &Store,
            &crate::storage::ReadOutcome,
        ),
        (With<Importing>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, input, store, result) in &operations {
        commands
            .entity(entity)
            .remove::<crate::storage::ReadOutcome>();
        let manifest = match &result.0 {
            Ok(manifest) => manifest.clone(),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationFinished, OperationFailed(error.clone())));
                continue;
            }
        };
        let path = if let Ok(relative) = input.path.strip_prefix("~") {
            store.paths.home.join(relative)
        } else if input.path.is_absolute() {
            input.path.clone()
        } else {
            match env::current_dir() {
                Ok(cwd) => cwd.join(&input.path),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((OperationFinished, OperationFailed(error.to_string())));
                    continue;
                }
            }
        };
        commands
            .entity(entity)
            .insert((manifest, crate::storage::PendingFileRead(path)));
    }
}

fn commit(
    mut operations: Query<
        (
            Entity,
            &ImportNpmManifest,
            &crate::storage::FileReadOutcome,
            &mut ToolsManifest,
        ),
        (With<Importing>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, input, source, mut manifest) in &mut operations {
        commands
            .entity(entity)
            .remove::<crate::storage::FileReadOutcome>();
        let source = match &source.0 {
            Ok(source) => source,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationFinished, OperationFailed(error.clone())));
                continue;
            }
        };
        let document = match NpmManifest::try_from(source.as_str()) {
            Ok(document) => document,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationFinished, OperationFailed(error.to_string())));
                continue;
            }
        };
        if document.packages.is_empty() {
            commands.entity(entity).insert((
                OperationFinished,
                OperationFailed(format!("no dependencies found in {}", input.path.display())),
            ));
            continue;
        }
        let mut packages = 0;
        for name in &document.packages {
            if !manifest
                .packages
                .get("npm")
                .is_some_and(|existing| existing.iter().any(|package| package == name))
            {
                packages += 1;
            }
            *manifest =
                ToolsManifest::from((mem::take(&mut *manifest), "npm", name.as_str(), true));
        }
        commands.entity(entity).insert((
            NpmPlan { packages },
            crate::storage::WriteSpec {
                manifest: manifest.clone(),
                retain_lease: true,
            },
        ));
    }
}

fn save(
    operations: Query<
        (Entity, &NpmPlan, &crate::storage::WriteOutcome),
        (With<Importing>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, plan, result) in &operations {
        commands
            .entity(entity)
            .remove::<crate::storage::WriteOutcome>();
        match &result.0 {
            Ok(()) => {
                commands.entity(entity).insert(ImportedNpmManifest {
                    packages: plan.packages,
                });
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationFinished, OperationFailed(error.clone())));
            }
        }
        commands.entity(entity).remove::<(
            Importing,
            NpmPlan,
            Store,
            ToolsManifest,
            crate::storage::StoreLease,
            vmux_ecs::OperationRetained,
        )>();
    }
}

fn drain(
    operations: Query<
        Entity,
        (
            With<Importing>,
            With<OperationFinished>,
            Without<crate::storage::ReadSpec>,
            Without<crate::storage::WriteSpec>,
            Without<crate::storage::PendingFileRead>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &operations {
        commands.entity(entity).remove::<(
            Importing,
            NpmPlan,
            Store,
            ToolsManifest,
            crate::storage::StoreLease,
            vmux_ecs::OperationRetained,
            crate::storage::ReadOutcome,
            crate::storage::WriteOutcome,
            crate::storage::FileReadOutcome,
        )>();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NpmManifestError {
    InvalidJson(String),
}

impl fmt::Display for NpmManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(detail) => formatter.write_str(detail),
        }
    }
}

impl Error for NpmManifestError {}

pub struct NpmManifest {
    pub packages: Vec<String>,
}

impl TryFrom<&str> for NpmManifest {
    type Error = NpmManifestError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let document: serde_json::Value = serde_json::from_str(source)
            .map_err(|error| NpmManifestError::InvalidJson(error.to_string()))?;
        let mut packages = Vec::new();
        for field in ["dependencies", "devDependencies", "optionalDependencies"] {
            if let Some(entries) = document.get(field).and_then(serde_json::Value::as_object) {
                packages.extend(entries.keys().cloned());
            }
        }
        let () = crate::BrewPackageNames(&mut packages).into();
        Ok(Self { packages })
    }
}

#[cfg(test)]
impl NpmManifest {
    pub fn parse(source: &str) -> Result<Self, NpmManifestError> {
        Self::try_from(source)
    }
}
