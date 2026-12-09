use bevy::prelude::*;
use vmux_ecs::{IoTask, OperationCompleted, TaskError};

use super::super::{Cancellation, McpCatalogServer, McpCompletion};
use super::{
    AccountLookup, Active, CallbackState, Code, CredentialLease, CredentialRestored,
    CredentialWritten, Credentials, DevicePollOutcome, DevicePolling, Idle, OriginalCredential,
    OriginalManifest, Phase, PhaseState, Pkce, PrimaryFailure, ProposedCredential, Source, Stage,
};
use crate::ToolStore;
use crate::driver::oauth::{
    AuthorizationServer, ClientRegistration, DeviceAuthorization,
    OauthCallback as CallbackListener, OauthTransport as Http, ProtectedResource, TokenResponse,
};
use crate::storage::{StoreLease, WriteRequest, WriteResult};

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
                storage.store(&id, &proposed).map(|_| CredentialWritten)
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
            &McpCatalogServer,
            &OriginalManifest,
            Option<&WriteResult>,
            Option<&WriteRequest>,
        ),
        (With<Active>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, phase, source, server, original, result, pending) in &requests {
        if !matches!(phase.0, Phase::ManifestWrite) {
            continue;
        }
        if let Some(result) = result {
            commands.entity(entity).remove::<WriteResult>();
            match &result.0 {
                Ok(()) => {
                    commands.entity(entity).insert(PhaseState(Phase::Complete));
                }
                Err(error) => {
                    commands.entity(entity).insert((
                        PrimaryFailure(error.clone()),
                        PhaseState(Phase::ManifestRollback),
                    ));
                }
            }
        } else if pending.is_none() {
            let mut manifest = original.0.as_ref().unwrap().clone();
            manifest.mcp.servers.insert(
                source.id.clone(),
                super::super::McpCatalogServerOps(server).manifest(),
            );
            commands.entity(entity).insert(WriteRequest {
                manifest,
                retain_lease: true,
            });
        }
    }
}

fn rollback(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &Credentials,
            &OriginalManifest,
            &OriginalCredential,
            Option<&WriteResult>,
            Option<&WriteRequest>,
            Option<&CredentialRestored>,
            Option<&TaskError<CredentialRestored>>,
        ),
        (With<Active>, Idle),
    >,
    mut failures: Query<&mut PrimaryFailure>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (
        entity,
        phase,
        source,
        credentials,
        original,
        old,
        manifest,
        pending,
        credential_done,
        credential_error,
    ) in &requests
    {
        if matches!(phase.0, Phase::ManifestRollback) {
            if let Some(result) = manifest {
                commands.entity(entity).remove::<WriteResult>();
                if let Err(error) = &result.0
                    && let Ok(mut failure) = failures.get_mut(entity)
                {
                    failure
                        .0
                        .push_str(&format!("; manifest rollback failed: {error}"));
                }
                commands
                    .entity(entity)
                    .insert(PhaseState(Phase::CredentialRollback));
                vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
            } else if pending.is_none() {
                commands.entity(entity).insert(WriteRequest {
                    manifest: original.0.as_ref().unwrap().clone(),
                    retain_lease: true,
                });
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
                result.map(|_| CredentialRestored)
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
