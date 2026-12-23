use super::ConfigurationFor;
use crate::host::lsp::store::PackageStore;
use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_tool::state::{
    ToolInstallRequest, ToolOperationKey, ToolOperationKind, ToolUninstallRequest,
    ToolUpdateRequest,
};
use vmux_tool::{
    ToolOperationFailed, ToolOperationFinished, ToolOperationRequest, ToolOperationRouteSet,
    ToolProviderTarget, ToolStoreOperation, ToolStoreTarget,
};

use super::{Accepted, Configuration, Context, Done, Preparation, Removal, Selection};
use crate::host::lsp::install_runtime as package;
use crate::host::lsp::package_path::PackageName;
use crate::host::lsp::removal;

pub(super) struct RoutingPlugin;

impl Plugin for RoutingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                install::<ToolInstallRequest>,
                install::<ToolUpdateRequest>,
                uninstall,
            )
                .in_set(ToolOperationRouteSet),
        )
        .add_systems(
            PostUpdate,
            (
                release::<ToolInstallRequest>,
                release::<ToolUpdateRequest>,
                release::<ToolUninstallRequest>,
                orphaned,
                wake,
            )
                .after(vmux_job::JobSet::Cleanup),
        );
    }
}

type InstallRequests<'w, 's, R> = Query<
    'w,
    's,
    (
        Entity,
        &'static ToolOperationRequest<R>,
        &'static ToolStoreTarget,
        &'static ToolProviderTarget,
        &'static OperationState,
        Has<OperationRetained>,
    ),
    (Without<Selection>, Without<ToolOperationFinished>),
>;

fn install<R: Clone + Send + Sync + 'static>(
    requests: InstallRequests<'_, '_, R>,
    context: Context,
    mut commands: Commands,
) where
    ToolOperationKey: From<R>,
{
    for (entity, request, store, provider, state, retained) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || !context
                .providers
                .get(vmux_ecs::EntityTargetOps(*provider).entity())
                .is_ok_and(|provider| provider.0.id() == "lsp")
        {
            continue;
        }
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert(ToolStoreOperation);
        let key = ToolOperationKey::from(request.0.clone());
        if key.provider.id() != "lsp" {
            commands.entity(entity).insert((
                ToolOperationFailed("tool provider does not match request".into()),
                ToolOperationFinished,
            ));
            continue;
        }
        let id = key.item_id.trim();
        let Some((profile, packages, catalog_entity, catalog)) = context.catalog() else {
            continue;
        };
        let package = context
            .packages
            .iter()
            .find(|(_, package, parent)| {
                parent.parent() == catalog_entity && package.name.as_str() == id
            })
            .map(|(entity, _, _)| entity);
        let Some(package_entity) = package else {
            commands.entity(entity).insert((
                ToolStoreOperation,
                ToolOperationFinished,
                ToolOperationFailed(format!("package not in LSP catalog: {id}")),
            ));
            continue;
        };
        let Ok(current) = context
            .stores
            .get(vmux_ecs::EntityTargetOps(*store).entity())
        else {
            continue;
        };
        let native = commands
            .spawn((
                Name::new(format!("Prepare LSP tool {id}")),
                Operation::bundle("lsp.tool.prepare").unwrap(),
                OperationRetained,
                OperationTarget::new(entity),
                package::ConfigurationPending,
                package::Request {
                    package: package_entity,
                    store: PackageStore::at(packages.clone()),
                },
            ))
            .id();
        let message = if key.kind == ToolOperationKind::Update {
            format!("{id} updated")
        } else {
            format!("{id} installed")
        };
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert((
                ToolStoreOperation,
                OperationRetained,
                OperationState::Running,
                Accepted::<R>(PhantomData),
                Preparation(native),
                Selection {
                    store_entity: vmux_ecs::EntityTargetOps(*store).entity(),
                    store: current.clone(),
                    provider: vmux_ecs::EntityTargetOps(*provider).entity(),
                    profile,
                    packages,
                    catalog: Some((catalog_entity, catalog.revision)),
                    id: id.into(),
                    message,
                    release: !retained,
                },
            ));
    }
}

type UninstallRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ToolOperationRequest<ToolUninstallRequest>,
        &'static ToolStoreTarget,
        &'static ToolProviderTarget,
        &'static OperationState,
        Has<OperationRetained>,
    ),
    (Without<Selection>, Without<ToolOperationFinished>),
>;

fn uninstall(requests: UninstallRequests<'_, '_>, context: Context, mut commands: Commands) {
    for (entity, request, store, provider, state, retained) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || !context
                .providers
                .get(vmux_ecs::EntityTargetOps(*provider).entity())
                .is_ok_and(|provider| provider.0.id() == "lsp")
        {
            continue;
        }
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert(ToolStoreOperation);
        if request.0.provider.id() != "lsp" {
            commands.entity(entity).insert((
                ToolOperationFailed("tool provider does not match request".into()),
                ToolOperationFinished,
            ));
            continue;
        }
        let name = match PackageName::parse(request.0.id.trim()) {
            Ok(name) => name,
            Err(error) => {
                commands.entity(entity).insert((
                    ToolStoreOperation,
                    ToolOperationFinished,
                    ToolOperationFailed(error.to_string()),
                ));
                continue;
            }
        };
        let Some(profile) = context.profile.entity() else {
            continue;
        };
        let Some(paths) = context.profile.paths() else {
            continue;
        };
        let packages = paths.lsp();
        let Ok(current) = context
            .stores
            .get(vmux_ecs::EntityTargetOps(*store).entity())
        else {
            continue;
        };
        let native = commands
            .spawn((
                Name::new(format!("Remove LSP tool {}", name.as_str())),
                Operation::bundle("lsp.tool.remove").unwrap(),
                OperationRetained,
                OperationTarget::new(entity),
                package::ConfigurationPending,
                removal::Request {
                    store: PackageStore::at(packages.clone()),
                    name: name.clone(),
                },
            ))
            .id();
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert((
                ToolStoreOperation,
                OperationRetained,
                OperationState::Running,
                Accepted::<ToolUninstallRequest>(PhantomData),
                Removal(native),
                Selection {
                    store_entity: vmux_ecs::EntityTargetOps(*store).entity(),
                    store: current.clone(),
                    provider: vmux_ecs::EntityTargetOps(*provider).entity(),
                    profile,
                    packages,
                    catalog: None,
                    id: name.as_str().into(),
                    message: format!("{} removed", name.as_str()),
                    release: !retained,
                },
            ));
    }
}

type ReleaseOperations<'w, 's, R> = Query<
    'w,
    's,
    (Entity, &'static Selection, &'static OperationState),
    (
        With<Done>,
        With<Accepted<R>>,
        Without<Preparation>,
        Without<Removal>,
        Without<Configuration>,
    ),
>;

fn release<R: Send + Sync + 'static>(
    operations: ReleaseOperations<'_, '_, R>,
    wake: Option<Res<vmux_ecs::JobWake>>,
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

type OrphanedNative<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static OperationTarget, Has<package::Released>),
    Or<(With<package::Request>, With<removal::Request>)>,
>;

fn orphaned(
    configurations: Query<(Entity, &ConfigurationFor), With<ToolOperationFinished>>,
    owners: Query<(), With<Selection>>,
    native: OrphanedNative<'_, '_>,
    drain: vmux_tool::ToolPackageDrain,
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
        if !owners.contains(owner.0) && drain.is_drained(entity) {
            commands.entity(entity).despawn();
        }
    }
}

type WakeReady<'w, 's> = Query<
    'w,
    's,
    Entity,
    Or<(
        Added<Preparation>,
        Added<Removal>,
        Added<Configuration>,
        Added<Done>,
    )>,
>;

fn wake(ready: WakeReady<'_, '_>, wake: Option<Res<vmux_ecs::JobWake>>) {
    if !ready.is_empty()
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}
