use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationRetained;
use vmux_ecs::OperationState;
use vmux_tool::state::{
    ToolAdoptRequest, ToolForgetRequest, ToolInstallRequest, ToolOperationKey,
    ToolUninstallRequest, ToolUpdateRequest,
};
use vmux_tool::{
    ToolOperationFailed, ToolOperationFinished, ToolOperationRequest, ToolOperationSucceeded,
    ToolProviderTarget, ToolStoreTarget,
};

use super::{
    Accepted, Configuration, ConfigurationFor, Context, Done, Preparation, Removal, Selection,
};
use crate::host::lsp::install_runtime as package;
use crate::host::lsp::removal;

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (
                    cancel::<ToolInstallRequest>,
                    cancel::<ToolUpdateRequest>,
                    cancel::<ToolUninstallRequest>,
                )
                    .in_set(vmux_ecs::ToolOperationSet::Cancel),
                cancel_configuration.in_set(vmux_ecs::ToolOperationSet::Cancel),
                prepared,
                removed,
                configured,
            )
                .chain()
                .before(package::InstallSet)
                .before(vmux_job::JobSet::Submit),
        );
    }
}

type CancelOperations<'w, 's, R> = Query<
    'w,
    's,
    (
        &'static Selection,
        Option<&'static ToolOperationRequest<R>>,
        Option<&'static ToolStoreTarget>,
        Option<&'static ToolProviderTarget>,
        &'static mut OperationState,
        Option<&'static Preparation>,
        Option<&'static Removal>,
    ),
    With<Accepted<R>>,
>;

fn cancel<R: Clone + Send + Sync + 'static>(
    mut operations: CancelOperations<'_, '_, R>,
    context: Context,
    mut commands: Commands,
) where
    ToolOperationKey: From<R>,
{
    for (selection, request, store, provider, mut state, preparation, removal) in &mut operations {
        let valid_request = request.is_some_and(|request| {
            let key = ToolOperationKey::from(request.0.clone());
            key.item_id.trim() == selection.id && key.provider.id() == "lsp"
        });
        if !context.accepts(selection, store, provider) || !valid_request {
            *state = OperationState::Canceled;
        }
        if *state == OperationState::Canceled
            && let Some(native) = preparation
                .map(|preparation| preparation.0)
                .or_else(|| removal.map(|removal| removal.0))
            && let Ok(mut native) = commands.get_entity(native)
        {
            native.try_insert(OperationState::Canceled);
        }
    }
}

fn cancel_configuration(
    configurations: Query<(Entity, &ConfigurationFor, &OperationState)>,
    owners: Query<(&Configuration, &OperationState, Has<ToolOperationFinished>), With<Selection>>,
    mut commands: Commands,
) {
    for (entity, owner, state) in &configurations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let current = owners
            .get(owner.0)
            .is_ok_and(|(configuration, state, finished)| {
                configuration.0 == entity
                    && !finished
                    && matches!(state, OperationState::Pending | OperationState::Running)
            });
        if !current {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

type PreparedOperations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Selection,
        &'static Preparation,
        &'static OperationState,
        Option<&'static ToolStoreTarget>,
        Option<&'static ToolProviderTarget>,
    ),
>;

fn prepared(
    operations: PreparedOperations<'_, '_>,
    native: Query<(
        &package::Completed,
        Option<&package::Lease>,
        Has<package::Released>,
    )>,
    context: Context,
    mut commands: Commands,
) {
    for (entity, selection, preparation, state, store, provider) in &operations {
        let Ok((result, lease, released)) = native.get(preparation.0) else {
            continue;
        };
        if !released {
            if let Err(error) = &result.0 {
                commands.entity(entity).insert((
                    ToolOperationFailed(error.clone()),
                    ToolOperationFinished,
                    OperationState::Failed,
                ));
            }
            continue;
        }
        commands.entity(preparation.0).despawn();
        commands.entity(entity).remove::<Preparation>();
        if *state == OperationState::Failed {
            commands.entity(entity).insert(Done);
            continue;
        }
        if *state != OperationState::Running || !context.accepts(selection, store, provider) {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        }
        if let Err(error) = &result.0 {
            commands.entity(entity).insert((
                Done,
                OperationState::Failed,
                ToolOperationFailed(error.clone()),
                ToolOperationFinished,
            ));
            continue;
        }
        let Ok(provider_id) = context.providers.get(selection.provider) else {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        };
        let provider = provider_id.0.clone();
        let child = commands
            .spawn((
                Name::new("Commit managed LSP package"),
                OperationRetained,
                ConfigurationFor(entity),
                ToolStoreTarget::new(selection.store_entity),
                ToolProviderTarget::new(selection.provider),
                ToolOperationRequest(ToolAdoptRequest {
                    provider,
                    id: selection.id.clone(),
                    value: String::new(),
                }),
            ))
            .id();
        if let Some(lease) = lease {
            commands.entity(child).insert(lease.clone());
        }
        commands.entity(entity).insert(Configuration(child));
    }
}

type RemovedOperations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Selection,
        &'static Removal,
        &'static OperationState,
        Option<&'static ToolStoreTarget>,
        Option<&'static ToolProviderTarget>,
    ),
>;

fn removed(
    operations: RemovedOperations<'_, '_>,
    native: Query<(&removal::Completed, Option<&package::Lease>), With<package::Released>>,
    context: Context,
    mut commands: Commands,
) {
    for (entity, selection, removal, state, store, provider) in &operations {
        let Ok((result, lease)) = native.get(removal.0) else {
            continue;
        };
        commands.entity(removal.0).despawn();
        commands.entity(entity).remove::<Removal>();
        if *state != OperationState::Running || !context.accepts(selection, store, provider) {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        }
        if let Err(error) = &result.0 {
            commands.entity(entity).insert((
                Done,
                OperationState::Failed,
                ToolOperationFailed(error.clone()),
                ToolOperationFinished,
            ));
            continue;
        }
        let Ok(provider_id) = context.providers.get(selection.provider) else {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        };
        let provider = provider_id.0.clone();
        let child = commands
            .spawn((
                Name::new("Commit LSP package removal"),
                OperationRetained,
                ConfigurationFor(entity),
                ToolStoreTarget::new(selection.store_entity),
                ToolProviderTarget::new(selection.provider),
                ToolOperationRequest(ToolForgetRequest {
                    provider,
                    id: selection.id.clone(),
                }),
            ))
            .id();
        if let Some(lease) = lease {
            commands.entity(child).insert(lease.clone());
        }
        commands.entity(entity).insert(Configuration(child));
    }
}

type ConfiguredOperations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Selection,
        &'static Configuration,
        &'static OperationState,
        Option<&'static ToolStoreTarget>,
        Option<&'static ToolProviderTarget>,
    ),
>;

fn configured(
    operations: ConfiguredOperations<'_, '_>,
    configured: Query<
        (
            Option<&ToolOperationSucceeded>,
            Option<&ToolOperationFailed>,
        ),
        With<ToolOperationFinished>,
    >,
    context: Context,
    drain: vmux_tool::ToolPackageDrain,
    mut commands: Commands,
) {
    for (entity, selection, configuration, state, store, provider) in &operations {
        if !drain.is_drained(configuration.0) {
            continue;
        }
        let Ok((success, failure)) = configured.get(configuration.0) else {
            continue;
        };
        commands.entity(configuration.0).despawn();
        commands
            .entity(entity)
            .remove::<Configuration>()
            .insert(Done);
        if *state != OperationState::Running || !context.accepts(selection, store, provider) {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        let mut operation = commands.entity(entity);
        if success.is_some() {
            operation.insert((
                OperationState::Succeeded,
                ToolOperationSucceeded(selection.message.clone()),
            ));
        } else {
            operation.insert((
                OperationState::Failed,
                ToolOperationFailed(
                    failure
                        .map(|failure| failure.0.clone())
                        .unwrap_or_else(|| "LSP package configuration canceled".into()),
                ),
            ));
        }
        operation.insert(ToolOperationFinished);
    }
}
