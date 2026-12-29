use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationRetained;
use vmux_ecs::OperationState;
use vmux_tool::state::{
    AdoptRequest, ForgetRequest, InstallRequest, OperationKey, UninstallRequest, UpdateRequest,
};
use vmux_tool::{
    OperationFailed, OperationFinished, OperationSpec, OperationSucceeded, ToolProviderTarget,
    ToolStoreTarget,
};

use super::{
    Accepted, Configuration, ConfigurationFor, Context, Done, Preparation, Removal, Selection,
};
use crate::install_runtime as package;
use crate::removal;

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Cancel, Phase::Advance)
                .chain()
                .before(package::InstallSet)
                .before(vmux_job::JobSet::Submit),
        )
        .add_systems(
            Update,
            (
                (
                    cancel::<InstallRequest>,
                    cancel::<UpdateRequest>,
                    cancel::<UninstallRequest>,
                ),
                cancel_configuration,
            )
                .chain()
                .in_set(vmux_ecs::ToolOperationSet::Cancel)
                .in_set(Phase::Cancel),
        )
        .add_systems(
            Update,
            (prepared, removed, configured)
                .chain()
                .in_set(Phase::Advance),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Cancel,
    Advance,
}

fn cancel<R: Clone + Send + Sync + 'static>(
    mut operations: Query<
        (
            &Selection,
            Option<&OperationSpec<R>>,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
            &mut OperationState,
            Option<&Preparation>,
            Option<&Removal>,
        ),
        With<Accepted<R>>,
    >,
    context: Context,
    mut commands: Commands,
) where
    OperationKey: From<R>,
{
    for (selection, request, store, provider, mut state, preparation, removal) in &mut operations {
        let valid_request = request.is_some_and(|request| {
            let key = OperationKey::from(request.0.clone());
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
    owners: Query<(&Configuration, &OperationState, Has<OperationFinished>), With<Selection>>,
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

fn prepared(
    operations: Query<
        '_,
        '_,
        (
            Entity,
            &'static Selection,
            &'static Preparation,
            &'static OperationState,
            Option<&'static ToolStoreTarget>,
            Option<&'static ToolProviderTarget>,
        ),
    >,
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
                    OperationFailed(error.clone()),
                    OperationFinished,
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
                OperationFailed(error.clone()),
                OperationFinished,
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
                OperationSpec(AdoptRequest {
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

fn removed(
    operations: Query<
        '_,
        '_,
        (
            Entity,
            &'static Selection,
            &'static Removal,
            &'static OperationState,
            Option<&'static ToolStoreTarget>,
            Option<&'static ToolProviderTarget>,
        ),
    >,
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
                OperationFailed(error.clone()),
                OperationFinished,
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
                OperationSpec(ForgetRequest {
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

fn configured(
    operations: Query<
        '_,
        '_,
        (
            Entity,
            &'static Selection,
            &'static Configuration,
            &'static OperationState,
            Option<&'static ToolStoreTarget>,
            Option<&'static ToolProviderTarget>,
        ),
    >,
    configured: Query<
        (Option<&OperationSucceeded>, Option<&OperationFailed>),
        With<OperationFinished>,
    >,
    context: Context,
    package_changes: Query<&vmux_tool::PackageRequester>,
    mut commands: Commands,
) {
    for (entity, selection, configuration, state, store, provider) in &operations {
        if package_changes
            .iter()
            .any(|requester| requester.0 == configuration.0)
        {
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
                OperationSucceeded(selection.message.clone()),
            ));
        } else {
            operation.insert((
                OperationState::Failed,
                OperationFailed(
                    failure
                        .map(|failure| failure.0.clone())
                        .unwrap_or_else(|| "LSP package configuration canceled".into()),
                ),
            ));
        }
        operation.insert(OperationFinished);
    }
}
