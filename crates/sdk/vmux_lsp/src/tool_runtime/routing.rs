use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::{
    EntityTargetOps, JobWake, OperationBundle, OperationRetained, OperationState, OperationTarget,
    ToolOperationSet,
};
use vmux_job::JobSet;
use vmux_profile::ActiveProfileQuery;
use vmux_tool::state::{
    InstallRequest, OperationKey, OperationKind, UninstallRequest, UpdateRequest,
};
use vmux_tool::{
    ExternalToolOperation, OperationFailed, OperationFinished, OperationSpec, PackageRequester,
    ProviderId, Store, StoreOperation, ToolProviderTarget, ToolStoreTarget,
};

use super::{Accepted, Configuration, ConfigurationFor, Done, Preparation, Removal, Selection};
use crate::catalog::Package;
use crate::catalog_runtime::{Catalog, Source as CatalogSource};
use crate::install_runtime as package;
use crate::package_path::PackageName;
use crate::removal;
use crate::store::{PackageLayout, PackageStore};

#[derive(QueryData)]
struct RouteRequest<R: Send + Sync + 'static> {
    entity: Entity,
    spec: &'static OperationSpec<R>,
    store: &'static ToolStoreTarget,
    provider: &'static ToolProviderTarget,
    state: &'static OperationState,
    retained: Has<OperationRetained>,
}

pub(super) struct RoutingPlugin;

impl Plugin for RoutingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                install::<InstallRequest>,
                install::<UpdateRequest>,
                uninstall,
            )
                .in_set(ToolOperationSet::Route),
        )
        .add_systems(
            PostUpdate,
            (
                release::<InstallRequest>,
                release::<UpdateRequest>,
                release::<UninstallRequest>,
                orphaned,
                wake,
            )
                .after(JobSet::Cleanup),
        );
    }
}

fn install<R: Clone + Send + Sync + 'static>(
    requests: Query<RouteRequest<R>, (Without<Selection>, Without<OperationFinished>)>,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    packages: Query<(Entity, &Package, &ChildOf)>,
    mut commands: Commands,
) where
    OperationKey: From<R>,
{
    for req in &requests {
        let provider_entity = EntityTargetOps(*req.provider).entity();
        if !matches!(req.state, OperationState::Pending | OperationState::Running)
            || !providers
                .get(provider_entity)
                .is_ok_and(|p| p.0.id() == "lsp")
        {
            continue;
        }
        commands
            .entity(req.entity)
            .remove::<ExternalToolOperation>()
            .insert(StoreOperation);
        let key = OperationKey::from(req.spec.0.clone());
        if key.provider.id() != "lsp" {
            commands.entity(req.entity).insert((
                OperationFailed("tool provider does not match request".into()),
                OperationFinished,
            ));
            continue;
        }
        let id = key.item_id.trim();
        let (Ok(profile_row), Ok((catalog_entity, catalog, source))) =
            (profiles.single(), catalogs.single())
        else {
            continue;
        };
        let profile = profile_row.entity;
        let packages_dir = profile_row.directories.0.lsp();
        if !catalog.ready
            || catalog.loading
            || source.profile != Some(profile)
            || source.cache != PackageLayout::from(&PackageStore::from(&packages_dir)).catalog_path
        {
            continue;
        }
        let Some(package_entity) = packages.iter().find_map(|(entity, package, parent)| {
            (parent.parent() == catalog_entity && package.name.as_ref() == id).then_some(entity)
        }) else {
            commands.entity(req.entity).insert((
                StoreOperation,
                OperationFinished,
                OperationFailed(format!("package not in LSP catalog: {id}")),
            ));
            continue;
        };
        let store_entity = EntityTargetOps(*req.store).entity();
        let Ok(current) = stores.get(store_entity) else {
            continue;
        };
        let native = commands
            .spawn((
                Name::new(format!("Prepare LSP tool {id}")),
                OperationBundle::named("lsp.tool.prepare"),
                OperationRetained,
                OperationTarget::new(req.entity),
                package::ConfigurationPending,
                package::PendingInstall {
                    package: package_entity,
                    store: PackageStore::from(packages_dir.clone()),
                },
            ))
            .id();
        let message = if key.kind == OperationKind::Update {
            format!("{id} updated")
        } else {
            format!("{id} installed")
        };
        commands.entity(req.entity).insert((
            OperationRetained,
            OperationState::Running,
            Accepted::<R>(PhantomData),
            Preparation(native),
            Selection {
                store_entity,
                store: current.clone(),
                provider: provider_entity,
                profile,
                packages: packages_dir,
                catalog: Some((catalog_entity, catalog.revision)),
                id: id.into(),
                message,
                release: !req.retained,
            },
        ));
    }
}

fn uninstall(
    requests: Query<
        RouteRequest<UninstallRequest>,
        (Without<Selection>, Without<OperationFinished>),
    >,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    mut commands: Commands,
) {
    for req in &requests {
        let provider_entity = EntityTargetOps(*req.provider).entity();
        if !matches!(req.state, OperationState::Pending | OperationState::Running)
            || !providers
                .get(provider_entity)
                .is_ok_and(|p| p.0.id() == "lsp")
        {
            continue;
        }
        commands
            .entity(req.entity)
            .remove::<ExternalToolOperation>()
            .insert(StoreOperation);
        if req.spec.0.provider.id() != "lsp" {
            commands.entity(req.entity).insert((
                OperationFailed("tool provider does not match request".into()),
                OperationFinished,
            ));
            continue;
        }
        let name = match PackageName::try_from(req.spec.0.id.trim()) {
            Ok(name) => name,
            Err(error) => {
                commands.entity(req.entity).insert((
                    StoreOperation,
                    OperationFinished,
                    OperationFailed(error.to_string()),
                ));
                continue;
            }
        };
        let Ok(current_profile) = profiles.single() else {
            continue;
        };
        let profile = current_profile.entity;
        let packages = current_profile.directories.0.lsp();
        let store_entity = EntityTargetOps(*req.store).entity();
        let Ok(current) = stores.get(store_entity) else {
            continue;
        };
        let native = commands
            .spawn((
                Name::new(format!("Remove LSP tool {name}")),
                OperationBundle::named("lsp.tool.remove"),
                OperationRetained,
                OperationTarget::new(req.entity),
                package::ConfigurationPending,
                removal::PendingRemoval {
                    store: PackageStore::from(packages.clone()),
                    name: name.clone(),
                },
            ))
            .id();
        commands.entity(req.entity).insert((
            OperationRetained,
            OperationState::Running,
            Accepted::<UninstallRequest>(PhantomData),
            Removal(native),
            Selection {
                store_entity,
                store: current.clone(),
                provider: provider_entity,
                profile,
                packages,
                catalog: None,
                id: name.to_string(),
                message: format!("{name} removed"),
                release: !req.retained,
            },
        ));
    }
}

fn release<R: Send + Sync + 'static>(
    operations: Query<
        (Entity, &Selection, &OperationState),
        (
            With<Done>,
            With<Accepted<R>>,
            Without<Preparation>,
            Without<Removal>,
            Without<Configuration>,
        ),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, selection, state) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut operation = commands.entity(entity);
        operation.remove::<(Selection, Done, Accepted<R>)>();
        if selection.release {
            operation.remove::<OperationRetained>();
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn orphaned(
    configurations: Query<(Entity, &ConfigurationFor), With<OperationFinished>>,
    owners: Query<(), With<Selection>>,
    native: Query<
        '_,
        '_,
        (Entity, &'static OperationTarget, Has<package::Released>),
        Or<(With<package::PendingInstall>, With<removal::PendingRemoval>)>,
    >,
    package_changes: Query<&PackageRequester>,
    mut commands: Commands,
) {
    for (entity, owner, released) in &native {
        if owners.contains(owner.entity()) {
            continue;
        }
        if released {
            commands.entity(entity).despawn();
        } else {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
    for (entity, owner) in &configurations {
        if !owners.contains(owner.0)
            && !package_changes
                .iter()
                .any(|requester| requester.0 == entity)
        {
            commands.entity(entity).despawn();
        }
    }
}

fn wake(
    _ready: Populated<
        '_,
        '_,
        Entity,
        Or<(
            Added<Preparation>,
            Added<Removal>,
            Added<Configuration>,
            Added<Done>,
        )>,
    >,
    If(wake): If<Res<JobWake>>,
) {
    wake.0.wake_by_ref();
}
