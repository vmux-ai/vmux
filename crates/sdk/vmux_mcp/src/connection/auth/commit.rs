use bevy::prelude::*;
use vmux_ecs::{IoTask, OperationCompleted, TaskError};

use super::super::{Cancellation, McpCatalogServer, McpCompletion};
use super::{
    AccountLookup, Active, CallbackState, Code, CredentialLease, CredentialRestored,
    CredentialWritten, Credentials, DevicePollOutcome, DevicePolling, Idle, OriginalCredential,
    OriginalManifest, Phase, PhaseState, Pkce, PrimaryFailure, ProposedCredential, Source, Stage,
};
use crate::mcp_config::McpServerOverride;
use crate::mcp_config::{McpConfigStore, McpConfigWritten};
use crate::oauth::{
    AuthorizationServer, ClientRegistration, DeviceAuthorization,
    OauthCallback as CallbackListener, OauthTransport as Http, ProtectedResource, TokenResponse,
};
use vmux_tool::state::ToolProvider;
use vmux_tool::storage::StoreLease;
use vmux_tool::{ToolInventoryChanged, ToolStore};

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

type CredentialWriteRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static Credentials,
        &'static ProposedCredential,
        Option<&'static CredentialWritten>,
        Option<&'static TaskError<CredentialWritten>>,
    ),
    (With<Active>, Idle),
>;

fn credential_write(requests: CredentialWriteRequests<'_, '_>, mut commands: Commands) {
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
            commands.entity(entity).insert(IoTask::spawn(async move {
                storage
                    .store(&id, &proposed)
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
            &ToolStore,
            &McpCatalogServer,
            &OriginalManifest,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
        ),
        (With<Active>, Idle),
    >,
    mut changed: MessageWriter<ToolInventoryChanged>,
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
            changed.write(ToolInventoryChanged(ToolProvider::new("mcp")));
        } else {
            let entry = McpServerOverride::Define(crate::mcp_config::McpServerSpec::from(server));
            let id = source.id.clone();
            let config_dir = store.paths.config_dir().to_path_buf();
            commands.entity(entity).insert(IoTask::spawn(async move {
                McpConfigStore::at(&config_dir)
                    .update_entry(&id, Some(entry))
                    .map(|()| McpConfigWritten)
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
            &OriginalManifest,
            &OriginalCredential,
            Option<&McpConfigWritten>,
            Option<&TaskError<McpConfigWritten>>,
            Option<&CredentialRestored>,
            Option<&TaskError<CredentialRestored>>,
        ),
        (With<Active>, Idle),
    >,
    mut failures: Query<&mut PrimaryFailure>,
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
                    changed.write(ToolInventoryChanged(ToolProvider::new("mcp")));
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
                commands.entity(entity).insert(IoTask::spawn(async move {
                    McpConfigStore::at(&config_dir)
                        .update_entry(&id, prior)
                        .map(|()| McpConfigWritten)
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
        Option<&'static PrimaryFailure>,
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
            ToolStore,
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
