use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AsyncIoTask, OperationCompleted, TaskError};
use vmux_profile::mcp_credentials::{McpCredentialsRemoved, McpCredentialsStored};

use super::super::{Cancellation, McpCatalogServer, McpCompletion};
use super::{
    AccountLookup, Active, ActiveIdle, CallbackState, Code, CredentialLease, CredentialRestored,
    CredentialWritten, Credentials, DevicePollOutcome, DevicePolling, OriginalCredential,
    OriginalManifest, Phase, PhaseState, Pkce, PrimaryFailure, ProposedCredential, Source, Stage,
};
use crate::mcp_config::ServerOverride;
use crate::mcp_config::{McpConfigStore, McpConfigWritten};
use crate::oauth::{
    AuthorizationServer, ClientRegistration, DeviceAuthorization,
    OauthCallback as CallbackListener, OauthTransport as Http, ProtectedResource, TokenResponse,
};
use vmux_tool::state::Provider;
use vmux_tool::storage::StoreLease;
use vmux_tool::{InventoryChanged, Store};

pub(super) struct CommitPlugin;

impl Plugin for CommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (credential_write, manifest_write, rollback, finish)
                .chain()
                .in_set(Stage::Commit),
        );
    }
}

fn credential_write(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &Credentials,
            &ProposedCredential,
            Option<&CredentialWritten>,
            Option<&TaskError<CredentialWritten>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, source, credentials, proposed, result, error) in &requests {
        if !matches!(phase.0, Phase::CredentialWrite) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::CredentialRollback),
            ));
        } else if result.is_some() {
            commands
                .entity(entity)
                .insert(PhaseState(Phase::ManifestWrite));
        } else {
            let id = source.id.clone();
            let storage = credentials.0.storage.clone();
            let proposed = proposed.0.clone();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    McpCredentialsStored::try_from((&storage, id.as_str(), &proposed))
                        .map(|_| CredentialWritten)
                        .map_err(|error| error.to_string())
                }));
        }
    }
}

fn manifest_write(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &Store,
            &McpCatalogServer,
            &OriginalManifest,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
        ),
        ActiveIdle,
    >,
    mut changed: MessageWriter<InventoryChanged>,
    mut commands: Commands,
) {
    for (entity, phase, source, store, server, _original, written, failure) in &requests {
        if !matches!(phase.0, Phase::ManifestWrite) {
            continue;
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .remove::<TaskError<McpConfigWritten>>()
                .insert((
                    PrimaryFailure(error.to_string()),
                    PhaseState(Phase::ManifestRollback),
                ));
        } else if written.is_some() {
            commands
                .entity(entity)
                .remove::<McpConfigWritten>()
                .insert(PhaseState(Phase::Complete));
            changed.write(InventoryChanged(Provider::new("mcp")));
        } else {
            let entry = ServerOverride::Define(crate::mcp_config::ServerSpec::from(server));
            let id = source.id.clone();
            let config_dir = store.paths.config_dir().to_path_buf();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    McpConfigWritten::try_from((
                        &McpConfigStore::from(config_dir.as_path()),
                        id.as_str(),
                        Some(entry),
                    ))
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
            &OriginalManifest,
            &OriginalCredential,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
            Option<&CredentialRestored>,
            Option<&TaskError<CredentialRestored>>,
        ),
        ActiveIdle,
    >,
    mut failures: Query<&mut PrimaryFailure>,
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
        if matches!(phase.0, Phase::ManifestRollback) {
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
                    .insert(PhaseState(Phase::CredentialRollback));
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
        } else if matches!(phase.0, Phase::CredentialRollback) {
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
    requests: Query<(Entity, &PhaseState, &Source, Option<&PrimaryFailure>), ActiveIdle>,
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
                disconnect: source.disconnect,
                success,
                message: message.clone(),
            })
            .remove::<(
                Active,
                PhaseState,
                CallbackListener,
                CallbackState,
                Http,
                Pkce,
                Code,
            )>();
        commands.entity(entity).remove::<(
            ProtectedResource,
            AuthorizationServer,
            ClientRegistration,
            TokenResponse,
            ProposedCredential,
        )>();
        commands.entity(entity).remove::<(
            OriginalManifest,
            OriginalCredential,
            StoreLease,
            CredentialLease,
        )>();
        commands.entity(entity).remove::<(
            Store,
            Credentials,
            McpCatalogServer,
            DeviceAuthorization,
            DevicePolling,
            DevicePollOutcome,
            AccountLookup,
            Cancellation,
        )>();
        commands.trigger(OperationCompleted {
            entity,
            result: if success { Ok(()) } else { Err(message) },
        });
    }
}
