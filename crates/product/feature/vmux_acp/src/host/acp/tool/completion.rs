use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationRetained, OperationState};
use vmux_tool::state::{
    AdoptRequest, ForgetRequest, InstallRequest, UninstallRequest, UpdateRequest,
};
use vmux_tool::{
    OperationFailed, OperationFinished, OperationSpec, OperationSucceeded, ToolProviderTarget,
    ToolStoreTarget,
};

use super::{
    Accepted, Configuration, ConfigurationFor, Context, Done, Preparation, Removal, Selection,
    ToolPhase,
};
use crate::host::acp::package;

pub(super) struct CompletionPlugin;

impl Plugin for CompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (prepared, removed, configured)
                .chain()
                .in_set(ToolPhase::Complete),
        )
        .add_systems(
            PostUpdate,
            (
                release::<InstallRequest>,
                release::<UpdateRequest>,
                release::<UninstallRequest>,
                orphaned,
            )
                .after(vmux_job::JobSet::Cleanup),
        );
    }
}

fn prepared(
    operations: Populated<(
        Entity,
        &Selection,
        &Preparation,
        &OperationState,
        Option<&ToolStoreTarget>,
        Option<&ToolProviderTarget>,
    )>,
    native: Query<(&package::Prepared, Option<&package::Lease>), With<package::Released>>,
    context: Context,
    mut commands: Commands,
) {
    for (entity, selection, preparation, state, store, provider) in &operations {
        let Ok((result, lease)) = native.get(preparation.0) else {
            continue;
        };
        commands.entity(preparation.0).despawn();
        commands.entity(entity).remove::<Preparation>();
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
                Name::new("Commit managed ACP package"),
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
    operations: Populated<(
        Entity,
        &Selection,
        &Removal,
        &OperationState,
        Option<&ToolStoreTarget>,
        Option<&ToolProviderTarget>,
    )>,
    native: Query<(&package::Removed, Option<&package::Lease>), With<package::Released>>,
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
                Name::new("Commit ACP package removal"),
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
    operations: Populated<(
        Entity,
        &Selection,
        &Configuration,
        &OperationState,
        Option<&ToolStoreTarget>,
        Option<&ToolProviderTarget>,
    )>,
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
                        .unwrap_or_else(|| "ACP package configuration canceled".into()),
                ),
            ));
        }
        operation.insert(OperationFinished);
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
    configurations: Populated<(Entity, &ConfigurationFor), With<OperationFinished>>,
    owners: Query<(), With<Selection>>,
    package_changes: Query<&vmux_tool::PackageRequester>,
    mut commands: Commands,
) {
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
