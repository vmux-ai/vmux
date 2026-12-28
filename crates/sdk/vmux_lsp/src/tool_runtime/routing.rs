use super::ConfigurationFor;
use crate::store::PackageStore;
use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{
    OperationBundle, OperationRetained, OperationState, OperationTarget, ToolOperationSet,
};
use vmux_tool::state::{
    InstallRequest, OperationKey, OperationKind, UninstallRequest, UpdateRequest,
};
use vmux_tool::{
    OperationFailed, OperationFinished, OperationSpec, StoreOperation, ToolProviderTarget,
    ToolStoreTarget,
};

use super::{Accepted, Configuration, Context, Done, Preparation, Removal, Selection};
use crate::install_runtime as package;
use crate::package_path::PackageName;
use crate::removal;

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
                .after(vmux_job::JobSet::Cleanup),
        );
    }
}

fn install<R: Clone + Send + Sync + 'static>(
    requests: Query<
        (
            Entity,
            &OperationSpec<R>,
            &ToolStoreTarget,
            &ToolProviderTarget,
            &OperationState,
            Has<OperationRetained>,
        ),
        (Without<Selection>, Without<OperationFinished>),
    >,
    context: Context,
    mut commands: Commands,
) where
    OperationKey: From<R>,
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
            .insert(StoreOperation);
        let key = OperationKey::from(request.0.clone());
        if key.provider.id() != "lsp" {
            commands.entity(entity).insert((
                OperationFailed("tool provider does not match request".into()),
                OperationFinished,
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
                parent.parent() == catalog_entity && package.name.as_ref() == id
            })
            .map(|(entity, _, _)| entity);
        let Some(package_entity) = package else {
            commands.entity(entity).insert((
                StoreOperation,
                OperationFinished,
                OperationFailed(format!("package not in LSP catalog: {id}")),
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
                OperationBundle::named("lsp.tool.prepare"),
                OperationRetained,
                OperationTarget::new(entity),
                package::ConfigurationPending,
                package::PendingInstall {
                    package: package_entity,
                    store: PackageStore::from(packages.clone()),
                },
            ))
            .id();
        let message = if key.kind == OperationKind::Update {
            format!("{id} updated")
        } else {
            format!("{id} installed")
        };
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert((
                StoreOperation,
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

fn uninstall(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static OperationSpec<UninstallRequest>,
            &'static ToolStoreTarget,
            &'static ToolProviderTarget,
            &'static OperationState,
            Has<OperationRetained>,
        ),
        (Without<Selection>, Without<OperationFinished>),
    >,
    context: Context,
    mut commands: Commands,
) {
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
            .insert(StoreOperation);
        if request.0.provider.id() != "lsp" {
            commands.entity(entity).insert((
                OperationFailed("tool provider does not match request".into()),
                OperationFinished,
            ));
            continue;
        }
        let name = match PackageName::try_from(request.0.id.trim()) {
            Ok(name) => name,
            Err(error) => {
                commands.entity(entity).insert((
                    StoreOperation,
                    OperationFinished,
                    OperationFailed(error.to_string()),
                ));
                continue;
            }
        };
        let Ok(current_profile) = context.profiles.single() else {
            continue;
        };
        let profile = current_profile.entity;
        let packages = current_profile.directories.0.lsp();
        let Ok(current) = context
            .stores
            .get(vmux_ecs::EntityTargetOps(*store).entity())
        else {
            continue;
        };
        let native = commands
            .spawn((
                Name::new(format!("Remove LSP tool {name}")),
                OperationBundle::named("lsp.tool.remove"),
                OperationRetained,
                OperationTarget::new(entity),
                package::ConfigurationPending,
                removal::PendingRemoval {
                    store: PackageStore::from(packages.clone()),
                    name: name.clone(),
                },
            ))
            .id();
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert((
                StoreOperation,
                OperationRetained,
                OperationState::Running,
                Accepted::<UninstallRequest>(PhantomData),
                Removal(native),
                Selection {
                    store_entity: vmux_ecs::EntityTargetOps(*store).entity(),
                    store: current.clone(),
                    provider: vmux_ecs::EntityTargetOps(*provider).entity(),
                    profile,
                    packages,
                    catalog: None,
                    id: name.to_string(),
                    message: format!("{name} removed"),
                    release: !retained,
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

fn orphaned(
    configurations: Query<(Entity, &ConfigurationFor), With<OperationFinished>>,
    owners: Query<(), With<Selection>>,
    native: Query<
        '_,
        '_,
        (Entity, &'static OperationTarget, Has<package::Released>),
        Or<(With<package::PendingInstall>, With<removal::PendingRemoval>)>,
    >,
    package_changes: Query<&vmux_tool::PackageRequester>,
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
    If(wake): If<Res<vmux_ecs::JobWake>>,
) {
    wake.0.wake_by_ref();
}
