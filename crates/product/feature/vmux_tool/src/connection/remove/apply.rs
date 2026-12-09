use bevy::prelude::*;
use vmux_ecs::{IoTask, OperationCompleted, TaskError};

use super::super::auth::{Credentials, Source};
use super::super::{McpCatalogServer, McpCompletion};
use super::{
    Active, Credential, CredentialLease, CredentialRemoved, CredentialRestored, Failure, Idle,
    Manifest, Phase, PhaseState, Stage,
};
use crate::ToolStore;
use crate::storage::{StoreLease, WriteRequest, WriteResult};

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
            &Manifest,
            Option<&WriteResult>,
            Option<&WriteRequest>,
        ),
        (With<Active>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, phase, source, original, result, pending) in &requests {
        if !matches!(phase.0, Phase::WriteManifest) {
            continue;
        }
        if let Some(result) = result {
            commands.entity(entity).remove::<WriteResult>();
            match &result.0 {
                Ok(()) => {
                    commands
                        .entity(entity)
                        .insert(PhaseState(Phase::RemoveCredential));
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((Failure(error.clone()), PhaseState(Phase::RestoreManifest)));
                }
            }
        } else if pending.is_none() {
            let mut manifest = original.0.as_ref().unwrap().clone();
            manifest.mcp.servers.remove(&source.id);
            commands.entity(entity).insert(WriteRequest {
                manifest,
                retain_lease: true,
            });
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
                storage.remove(&id).map(|_| CredentialRemoved)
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
            &Credentials,
            &Manifest,
            &Credential,
            Option<&WriteResult>,
            Option<&WriteRequest>,
            Option<&CredentialRestored>,
            Option<&TaskError<CredentialRestored>>,
        ),
        (With<Active>, Idle),
    >,
    mut failures: Query<&mut Failure>,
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
        if matches!(phase.0, Phase::RestoreManifest) {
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
                    .insert(PhaseState(Phase::RestoreCredential));
                vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
            } else if pending.is_none() {
                commands.entity(entity).insert(WriteRequest {
                    manifest: original.0.as_ref().unwrap().clone(),
                    retain_lease: true,
                });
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
