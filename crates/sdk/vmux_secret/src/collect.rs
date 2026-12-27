use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use tracing::warn;
use vmux_task::TaskError;

use crate::SecretSet;
use crate::model::{
    Deleted, Failed, KeychainTaskOutput, Loaded, Operation, Outcome, OutcomeKind, SecretError,
    Stored,
};

pub(super) struct CollectPlugin;

impl Plugin for CollectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, retire.in_set(SecretSet::Retire))
            .add_systems(
                Update,
                (apply_succeeded, apply_failed).in_set(SecretSet::Collect),
            );
    }
}

fn retire(mut commands: Commands, completed: Query<Entity, (With<Operation>, With<Outcome>)>) {
    for entity in &completed {
        commands.entity(entity).despawn();
    }
}

fn apply_succeeded(
    mut commands: Commands,
    completed: Query<(Entity, &Operation, &KeychainTaskOutput)>,
    mut stored: MessageWriter<Stored>,
    mut loaded: MessageWriter<Loaded>,
    mut deleted: MessageWriter<Deleted>,
) {
    for (entity, operation, output) in &completed {
        commands
            .entity(entity)
            .remove::<KeychainTaskOutput>()
            .insert(Outcome {
                kind: output.kind,
                value: output.value.clone(),
                error: None,
            });
        match output.kind {
            OutcomeKind::Stored => {
                stored.write(Stored {
                    store: operation.store,
                    key: operation.key.clone(),
                });
            }
            OutcomeKind::Loaded => {
                loaded.write(Loaded {
                    store: operation.store,
                    key: operation.key.clone(),
                    value: output.value.clone(),
                });
            }
            OutcomeKind::Deleted => {
                deleted.write(Deleted {
                    store: operation.store,
                    key: operation.key.clone(),
                });
            }
            OutcomeKind::Failed => {}
        }
    }
}

fn apply_failed(
    mut commands: Commands,
    failed_tasks: Query<(
        Entity,
        &Operation,
        &TaskError<KeychainTaskOutput, SecretError>,
    )>,
    mut failed: MessageWriter<Failed>,
) {
    for (entity, operation, task_error) in &failed_tasks {
        let error = task_error
            .error()
            .cloned()
            .unwrap_or_else(|| SecretError::Platform("secret task panicked".to_string()));
        warn!(
            service = %operation.key.service,
            account = %operation.key.account,
            %error,
            "secret backend operation failed"
        );
        commands
            .entity(entity)
            .remove::<TaskError<KeychainTaskOutput, SecretError>>()
            .insert(Outcome {
                kind: OutcomeKind::Failed,
                value: None,
                error: Some(error.clone()),
            });
        failed.write(Failed {
            store: operation.store,
            key: operation.key.clone(),
            error,
        });
    }
}
