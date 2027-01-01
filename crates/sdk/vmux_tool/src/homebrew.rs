use std::any::TypeId;
use std::env;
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
    ProviderId, StoreOperation, ToolOperationRouteSet, ToolProviderTarget, ToolStoreTarget,
    ToolTaskSet,
};

pub struct HomebrewToolPlugin;

impl Plugin for HomebrewToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::homebrew_inventory::HomebrewInventoryPlugin);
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

fn spawn(mut commands: Commands) {
    let formula = commands
        .spawn((ProviderBinding {
            feature: FeatureId(TypeId::of::<crate::Feature>()),
            index: 0,
        },))
        .id();
    let cask = commands
        .spawn((ProviderBinding {
            feature: FeatureId(TypeId::of::<crate::Feature>()),
            index: 1,
        },))
        .id();
    commands.entity(formula).insert((
        crate::observation::Handler,
        crate::observation::PackageProvider,
    ));
    commands.entity(cask).insert((
        crate::observation::Handler,
        crate::observation::PackageProvider,
    ));
}

fn route(
    requests: Query<
        (Entity, &OperationSpec<ImportRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<&ProviderId>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers
            .get(Entity::from(*provider))
            .is_ok_and(|id| matches!(id.0.0.as_str(), "homebrew-formula" | "homebrew-cask"))
        {
            continue;
        }
        let request = &operation.0;
        let path = request.value.trim();
        if path.is_empty() {
            continue;
        }
        commands
            .entity(entity)
            .insert((StoreOperation, ImportBrewfile { path: path.into() }));
    }
}

fn finish(
    operations: Query<
        (Entity, &ImportedBrewfile),
        (With<StoreOperation>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, output) in &operations {
        commands.entity(entity).insert((
            OperationFinished,
            OperationSucceeded(format!(
                "imported {} formulae and {} casks",
                output.formulae, output.casks
            )),
        ));
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ImportBrewfile {
    pub path: PathBuf,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportedBrewfile {
    pub formulae: usize,
    pub casks: usize,
}

#[derive(Component)]
struct BrewPlan {
    formulae: usize,
    casks: usize,
}

#[derive(Component)]
struct Importing;

fn import(
    operations: Query<
        (
            Entity,
            &ImportBrewfile,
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
            &ImportBrewfile,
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
            &ImportBrewfile,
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
        let document = BrewfileImport::from(source.as_str());
        if document.formulae.is_empty() && document.casks.is_empty() {
            commands.entity(entity).insert((
                OperationFinished,
                OperationFailed(format!(
                    "no formulae or casks found in {}",
                    input.path.display()
                )),
            ));
            continue;
        }
        let mut formulae = 0;
        for name in &document.formulae {
            if !manifest
                .packages
                .get("homebrew-formula")
                .is_some_and(|packages| packages.iter().any(|package| package == name))
            {
                formulae += 1;
            }
            *manifest = ToolsManifest::from((
                mem::take(&mut *manifest),
                "homebrew-formula",
                name.as_str(),
                true,
            ));
        }
        let mut casks = 0;
        for name in &document.casks {
            if !manifest
                .packages
                .get("homebrew-cask")
                .is_some_and(|packages| packages.iter().any(|package| package == name))
            {
                casks += 1;
            }
            *manifest = ToolsManifest::from((
                mem::take(&mut *manifest),
                "homebrew-cask",
                name.as_str(),
                true,
            ));
        }
        commands.entity(entity).insert((
            BrewPlan { formulae, casks },
            crate::storage::BrewfileTemplate(source.clone()),
            crate::storage::WriteSpec {
                manifest: manifest.clone(),
                retain_lease: true,
            },
        ));
    }
}

fn save(
    operations: Query<
        (Entity, &BrewPlan, &crate::storage::WriteOutcome),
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
                commands.entity(entity).insert(ImportedBrewfile {
                    formulae: plan.formulae,
                    casks: plan.casks,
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
            BrewPlan,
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
            BrewPlan,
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrewfileImport {
    pub formulae: Vec<String>,
    pub casks: Vec<String>,
}

impl From<&str> for BrewfileImport {
    fn from(source: &str) -> Self {
        let mut import = Self::default();
        for line in source.lines() {
            let trimmed = line.trim_start();
            let (target, rest) = if let Some(rest) = trimmed.strip_prefix("brew") {
                (&mut import.formulae, rest)
            } else if let Some(rest) = trimmed.strip_prefix("cask") {
                (&mut import.casks, rest)
            } else {
                continue;
            };
            if !rest.starts_with(char::is_whitespace) {
                continue;
            }
            let mut chars = rest.trim_start().chars();
            let Some(quote) = chars.next() else {
                continue;
            };
            if !matches!(quote, '\'' | '"') {
                continue;
            }
            let mut escaped = false;
            let mut name = String::new();
            for character in chars {
                if escaped {
                    name.push(character);
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == quote {
                    if !name.is_empty() {
                        target.push(name);
                    }
                    break;
                } else {
                    name.push(character);
                }
            }
        }
        let () = crate::BrewPackageNames(&mut import.formulae).into();
        let () = crate::BrewPackageNames(&mut import.casks).into();
        import
    }
}
