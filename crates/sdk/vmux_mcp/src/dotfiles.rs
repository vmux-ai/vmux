use std::any::TypeId;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{Added, Commands, Component as EcsComponent, Entity, Query, With, Without};
use bevy_ecs::schedule::IntoScheduleConfigs;
use serde::{Deserialize, Serialize};
use vmux_manifest::manifest::FeatureId;
#[cfg(feature = "host")]
use vmux_tool::observation::Handler;
use vmux_tool::state::{
    AdoptRequest, ImportRequest, InstallRequest, LinkRequest, UninstallRequest, UnlinkRequest,
    UpdateRequest,
};

pub use vmux_tool::DotfilesManifest;
use vmux_tool::{
    OperationFinished, OperationSpec, OperationSucceeded, ProviderBinding, StoreOperation,
    ToolOperationRouteSet, ToolProviderTarget, ToolStoreTarget, ToolTaskSet,
};

pub struct DotfileToolPlugin;

#[derive(EcsComponent)]
struct DotfileProvider;

impl Plugin for DotfileToolPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "host")]
        app.add_plugins((
            crate::dotfile_inventory::DotfileInventoryPlugin,
            crate::dotfile_ops::DotfileOperationsPlugin,
            crate::dotfile_staging::DotfileImportPlugin,
        ));
        app.add_systems(Startup, spawn_provider)
            .add_systems(
                Update,
                (
                    route_import,
                    route_adopt,
                    route_install,
                    route_update,
                    route_link,
                    route_uninstall,
                    route_unlink,
                )
                    .in_set(ToolOperationRouteSet),
            )
            .add_systems(
                Update,
                (
                    complete_import,
                    complete_available_import,
                    complete_link,
                    complete_disable,
                    complete_adoption,
                )
                    .after(ToolTaskSet::Apply),
            );
    }
}

fn spawn_provider(mut commands: Commands) {
    let provider = commands
        .spawn((
            ProviderBinding {
                feature: FeatureId(TypeId::of::<crate::Feature>()),
                index: 1,
            },
            DotfileProvider,
        ))
        .id();
    #[cfg(feature = "host")]
    commands.entity(provider).insert(Handler);
    #[cfg(not(feature = "host"))]
    let _ = provider;
}

fn route_import(
    requests: Query<
        (Entity, &OperationSpec<ImportRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<DotfileProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        let value = request.value.trim();
        let mut entity = commands.entity(entity);
        if value.is_empty() {
            entity.insert((StoreOperation, ImportAvailableDotfiles));
        } else {
            entity.insert((StoreOperation, ImportDotfiles { path: value.into() }));
        }
    }
}

fn route_adopt(
    requests: Query<
        (Entity, &OperationSpec<AdoptRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<DotfileProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        if request.id.trim().is_empty() || request.value.trim().is_empty() {
            continue;
        }
        commands.entity(entity).insert((
            StoreOperation,
            AdoptDotfile {
                path: request.value.trim().into(),
                package: request.id.trim().into(),
            },
        ));
    }
}

fn route_install(
    requests: Query<
        (Entity, &OperationSpec<InstallRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<DotfileProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        if !request.id.trim().is_empty() {
            commands.entity(entity).insert((
                StoreOperation,
                LinkDotfilePackage {
                    package: request.id.trim().into(),
                },
            ));
        }
    }
}

fn route_update(
    requests: Query<
        (Entity, &OperationSpec<UpdateRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<DotfileProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        if !request.id.trim().is_empty() {
            commands.entity(entity).insert((
                StoreOperation,
                LinkDotfilePackage {
                    package: request.id.trim().into(),
                },
            ));
        }
    }
}

fn route_link(
    requests: Query<
        (Entity, &OperationSpec<LinkRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<DotfileProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        if !request.id.trim().is_empty() {
            commands.entity(entity).insert((
                StoreOperation,
                LinkDotfilePackage {
                    package: request.id.trim().into(),
                },
            ));
        }
    }
}

fn route_uninstall(
    requests: Query<
        (
            Entity,
            &OperationSpec<UninstallRequest>,
            &ToolProviderTarget,
        ),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<DotfileProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        if !request.id.trim().is_empty() {
            commands.entity(entity).insert((
                StoreOperation,
                DisableDotfilePackage {
                    package: request.id.trim().into(),
                },
            ));
        }
    }
}

fn route_unlink(
    requests: Query<
        (Entity, &OperationSpec<UnlinkRequest>, &ToolProviderTarget),
        Added<ToolStoreTarget>,
    >,
    providers: Query<(), With<DotfileProvider>>,
    mut commands: Commands,
) {
    for (entity, operation, provider) in &requests {
        if !providers.contains(Entity::from(*provider)) {
            continue;
        }
        let request = &operation.0;
        if !request.id.trim().is_empty() {
            commands.entity(entity).insert((
                StoreOperation,
                DisableDotfilePackage {
                    package: request.id.trim().into(),
                },
            ));
        }
    }
}

fn complete_import(
    operations: Query<
        (Entity, &ImportedDotfiles),
        (With<StoreOperation>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, output) in &operations {
        commands.entity(entity).insert((
            OperationFinished,
            OperationSucceeded(format!("imported {} dotfile package(s)", output.packages)),
        ));
    }
}

fn complete_available_import(
    operations: Query<
        (Entity, &ImportedAvailableDotfiles),
        (With<StoreOperation>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, output) in &operations {
        commands.entity(entity).insert((
            OperationFinished,
            OperationSucceeded(format!("imported {} dotfile package(s)", output.packages)),
        ));
    }
}

fn complete_link(
    operations: Query<
        (Entity, &LinkedDotfilePackage),
        (With<StoreOperation>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, output) in &operations {
        commands.entity(entity).insert((
            OperationFinished,
            OperationSucceeded(format!("linked {} file(s)", output.files)),
        ));
    }
}

fn complete_disable(
    operations: Query<
        (Entity, &DisabledDotfilePackage),
        (With<StoreOperation>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, output) in &operations {
        commands.entity(entity).insert((
            OperationFinished,
            OperationSucceeded(format!("unlinked {} file(s)", output.files)),
        ));
    }
}

fn complete_adoption(
    operations: Query<
        (Entity, &AdoptedDotfile),
        (With<StoreOperation>, Without<OperationFinished>),
    >,
    mut commands: Commands,
) {
    for (entity, output) in &operations {
        commands.entity(entity).insert((
            OperationFinished,
            OperationSucceeded(format!("adopted {}", output.path.display())),
        ));
    }
}

#[derive(EcsComponent, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiscoverDotfilePackages;

#[cfg(feature = "host")]
#[derive(EcsComponent, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct DiscoveredDotfilePackages {
    pub(crate) packages: Vec<String>,
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct PlanDotfilePackage {
    pub(crate) package: String,
}

#[cfg(test)]
impl PlanDotfilePackage {
    pub fn new(package: impl Into<String>) -> Self {
        Self {
            package: package.into(),
        }
    }
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct ImportDotfiles {
    pub(crate) path: PathBuf,
}

#[cfg(test)]
impl ImportDotfiles {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

#[derive(EcsComponent, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ImportedDotfiles {
    pub(crate) packages: usize,
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct ImportAvailableDotfiles;

#[derive(EcsComponent, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ImportedAvailableDotfiles {
    pub(crate) packages: usize,
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct LinkDotfilePackage {
    pub(crate) package: String,
}

#[cfg(test)]
impl LinkDotfilePackage {
    pub fn new(package: impl Into<String>) -> Self {
        Self {
            package: package.into(),
        }
    }
}

#[derive(EcsComponent, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LinkedDotfilePackage {
    pub(crate) files: usize,
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct DisableDotfilePackage {
    pub(crate) package: String,
}

#[cfg(test)]
impl DisableDotfilePackage {
    pub fn new(package: impl Into<String>) -> Self {
        Self {
            package: package.into(),
        }
    }
}

#[derive(EcsComponent, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DisabledDotfilePackage {
    pub(crate) files: usize,
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct UnlinkDotfilePackage {
    pub(crate) package: String,
}

#[cfg(feature = "host")]
#[derive(EcsComponent, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UnlinkedDotfilePackage {
    pub(crate) files: usize,
}

#[derive(EcsComponent, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApplyEnabledDotfiles;

#[cfg(feature = "host")]
#[derive(EcsComponent, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AppliedEnabledDotfiles {
    pub(crate) files: usize,
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct AdoptDotfile {
    pub(crate) path: PathBuf,
    pub(crate) package: String,
}

#[cfg(test)]
impl AdoptDotfile {
    pub fn new(path: impl Into<PathBuf>, package: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            package: package.into(),
        }
    }
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub(super) struct AdoptedDotfile {
    pub(crate) path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DotfileLinkState {
    Linked,
    Missing,
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DotfileLink {
    pub source: PathBuf,
    pub target: PathBuf,
    pub state: DotfileLinkState,
}

#[derive(EcsComponent, Clone, Debug, PartialEq, Eq)]
pub struct DotfilePlan {
    pub package: String,
    pub links: Vec<DotfileLink>,
}
