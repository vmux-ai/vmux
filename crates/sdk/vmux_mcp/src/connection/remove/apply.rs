use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, AsyncIoTask, OperationCompleted, TaskError};
use vmux_profile::mcp_credentials::{McpCredentialsRemoved, McpCredentialsStored};

use super::super::auth::{Credentials, Source};
use super::super::{McpCatalogServer, McpCompletion};
use super::{
    ActiveIdle, Credential, CredentialLease, CredentialRemoved, CredentialRestored, Failure,
    Manifest, Phase, PhaseState, Stage,
};
use crate::mcp_config::{McpConfigStore, McpConfigWritten};
use vmux_tool::state::Provider;
use vmux_tool::storage::StoreLease;
use vmux_tool::{InventoryChanged, Store};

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
            &Store,
            &Manifest,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
        ),
        ActiveIdle,
    >,
    mut changed: MessageWriter<InventoryChanged>,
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
            changed.write(InventoryChanged(Provider::new("mcp")));
        } else {
            let _ = original;
            let id = source.id.clone();
            let config_dir = store.paths.config_dir().to_path_buf();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    McpConfigWritten::try_from((
                        &McpConfigStore::from(config_dir.as_path()),
                        id.as_str(),
                        None,
                    ))
                }));
        }
    }
}

fn delete(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &Credentials,
            Option<&CredentialRemoved>,
            Option<&TaskError<CredentialRemoved>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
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
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    McpCredentialsRemoved::try_from((&storage, id.as_str()))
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
            &Store,
            &Credentials,
            &Manifest,
            &Credential,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
            Option<&CredentialRestored>,
            Option<&TaskError<CredentialRestored>>,
        ),
        ActiveIdle,
    >,
    mut failures: Query<&mut Failure>,
    mut changed: MessageWriter<InventoryChanged>,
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
                    changed.write(InventoryChanged(Provider::new("mcp")));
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
                commands
                    .entity(entity)
                    .insert(AsyncIoTask::spawn(async move {
                        McpConfigWritten::try_from((
                            &McpConfigStore::from(config_dir.as_path()),
                            id.as_str(),
                            prior,
                        ))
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
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    let result = match old {
                        Some(old) => McpCredentialsStored::try_from((&storage, id.as_str(), &old))
                            .map(|_| ()),
                        None => {
                            McpCredentialsRemoved::try_from((&storage, id.as_str())).map(|_| ())
                        }
                    };
                    result
                        .map(|_| CredentialRestored)
                        .map_err(|error| error.to_string())
                }));
        }
    }
}

fn finish(
    requests: Query<(Entity, &PhaseState, &Source, Option<&Failure>), ActiveIdle>,
    mut commands: Commands,
) {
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
            .remove::<(Active, PhaseState, Store, Credentials, McpCatalogServer)>();
        commands
            .entity(entity)
            .remove::<(Manifest, Credential, StoreLease, CredentialLease)>();
        commands.trigger(OperationCompleted {
            entity,
            result: if success { Ok(()) } else { Err(message) },
        });
    }
}
