use bevy::prelude::*;
use vmux_ecs::{IoTask, OperationCompleted, TaskError};

use super::super::auth::{Credentials, Source};
use super::super::{McpCatalogServer, McpCompletion};
use super::{
    Active, Credential, CredentialLease, CredentialRemoved, CredentialRestored, Failure, Idle,
    Manifest, Phase, PhaseState, Stage,
};
use crate::mcp_config::{McpConfigStore, McpConfigWritten};
use vmux_tool::state::ToolProvider;
use vmux_tool::storage::StoreLease;
use vmux_tool::{ToolInventoryChanged, ToolStore};

pub(super) struct ApplyPlugin;

impl Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (write_manifest, delete, rollback, finish)
                .chain()
                .in_set(Stage::Commit),
        );
    }
}

fn write_manifest(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &ToolStore,
            &Manifest,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
        ),
        (With<Active>, Idle),
    >,
    mut changed: MessageWriter<ToolInventoryChanged>,
    mut commands: Commands,
) {
    for (entity, phase, source, store, original, written, failure) in &requests {
        if !matches!(phase.0, Phase::WriteManifest) {
            continue;
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .remove::<TaskError<McpConfigWritten>>()
                .insert((
                    Failure(error.to_string()),
                    PhaseState(Phase::RestoreManifest),
                ));
        } else if written.is_some() {
            commands
                .entity(entity)
                .remove::<McpConfigWritten>()
                .insert(PhaseState(Phase::RemoveCredential));
            changed.write(ToolInventoryChanged(ToolProvider::new("mcp")));
        } else {
            let _ = original;
            let id = source.id.clone();
            let config_dir = store.paths.config_dir().to_path_buf();
            commands.entity(entity).insert(IoTask::spawn(async move {
                McpConfigStore::at(&config_dir)
                    .update_entry(&id, None)
                    .map(|()| McpConfigWritten)
            }));
        }
    }
}

type RemoveCredentialRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static Credentials,
        Option<&'static CredentialRemoved>,
        Option<&'static TaskError<CredentialRemoved>>,
    ),
    (With<Active>, Idle),
>;

fn delete(requests: RemoveCredentialRequests<'_, '_>, mut commands: Commands) {
    for (entity, phase, source, credentials, done, error) in &requests {
        if !matches!(phase.0, Phase::RemoveCredential) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                Failure(error.to_string()),
                PhaseState(Phase::RestoreManifest),
            ));
        } else if done.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::Complete));
        } else {
            let id = source.id.clone();
            let storage = credentials.0.storage.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                storage
                    .remove(&id)
                    .map(|_| CredentialRemoved)
                    .map_err(|error| error.to_string())
            }));
        }
    }
}

fn rollback(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &ToolStore,
            &Credentials,
            &Manifest,
            &Credential,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
            Option<&CredentialRestored>,
            Option<&TaskError<CredentialRestored>>,
        ),
        (With<Active>, Idle),
    >,
    mut failures: Query<&mut Failure>,
    mut changed: MessageWriter<ToolInventoryChanged>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (
        entity,
        phase,
        source,
        store,
        credentials,
        original,
        old,
        written,
        write_error,
        credential_done,
        credential_error,
    ) in &requests
    {
        if matches!(phase.0, Phase::RestoreManifest) {
            if written.is_some() || write_error.is_some() {
                commands
                    .entity(entity)
                    .remove::<(McpConfigWritten, TaskError<McpConfigWritten>)>();
                if let Some(error) = write_error
                    && let Ok(mut failure) = failures.get_mut(entity)
                {
                    failure
                        .0
                        .push_str(&format!("; manifest rollback failed: {error}"));
                } else {
                    changed.write(ToolInventoryChanged(ToolProvider::new("mcp")));
                }
                commands
                    .entity(entity)
                    .insert(PhaseState(Phase::RestoreCredential));
                if let Some(wake) = wake.as_deref() {
                    wake.0.wake_by_ref();
                }
            } else {
                let prior = original
                    .0
                    .as_ref()
                    .and_then(|config| config.servers.get(&source.id).cloned());
                let id = source.id.clone();
                let config_dir = store.paths.config_dir().to_path_buf();
                commands.entity(entity).insert(IoTask::spawn(async move {
                    McpConfigStore::at(&config_dir)
                        .update_entry(&id, prior)
                        .map(|()| McpConfigWritten)
                }));
            }
        } else if matches!(phase.0, Phase::RestoreCredential) {
            if credential_done.is_some() || credential_error.is_some() {
                if let Some(error) = credential_error
                    && let Ok(mut failure) = failures.get_mut(entity)
                {
                    failure
                        .0
                        .push_str(&format!("; credential rollback failed: {error}"));
                }
                commands.entity(entity).insert(PhaseState(Phase::Complete));
                continue;
            }
            let id = source.id.clone();
            let storage = credentials.0.storage.clone();
            let old = old.0.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                let result = match old {
                    Some(old) => storage.store(&id, &old),
                    None => storage.remove(&id),
                };
                result
                    .map(|_| CredentialRestored)
                    .map_err(|error| error.to_string())
            }));
        }
    }
}

type FinishRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        Option<&'static Failure>,
    ),
    (With<Active>, Idle),
>;

fn finish(requests: FinishRequests<'_, '_>, mut commands: Commands) {
    for (entity, phase, source, failure) in &requests {
        if !matches!(phase.0, Phase::Complete) {
            continue;
        }
        let message = failure.map(|failure| failure.0.clone()).unwrap_or_default();
        let success = failure.is_none();
        commands
            .entity(entity)
            .insert(McpCompletion {
                id: source.id.clone(),
                disconnect: true,
                success,
                message: message.clone(),
            })
            .remove::<(Active, PhaseState, ToolStore, Credentials, McpCatalogServer)>();
        commands
            .entity(entity)
            .remove::<(Manifest, Credential, StoreLease, CredentialLease)>();
        commands.trigger(OperationCompleted {
            entity,
            result: if success { Ok(()) } else { Err(message) },
        });
    }
}
