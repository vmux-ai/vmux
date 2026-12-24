use bevy::prelude::*;
use vmux_ecs::profile::McpCredentials;
use vmux_ecs::{IoTask, TaskError};

use super::super::McpCatalogServer;
use super::super::auth::{Credentials, Source};
use super::{
    Active, Credential, CredentialLease, Failure, Idle, Manifest, Phase, PhaseState, Stage,
};
use crate::mcp_config::{McpConfigLoaded, McpConfigStore};
use vmux_tool::ToolStore;
use vmux_tool::storage::StoreLease;

pub(super) struct AcquirePlugin;

impl Plugin for AcquirePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                store_lock,
                credential_lock,
                read_manifest,
                read_credential,
                prepare,
            )
                .chain()
                .in_set(Stage::Acquire),
        );
    }
}

type StoreLockRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static ToolStore,
        Option<&'static StoreLease>,
        Option<&'static TaskError<StoreLease>>,
    ),
    (With<Active>, Idle),
>;

fn store_lock(requests: StoreLockRequests<'_, '_>, mut commands: Commands) {
    for (entity, phase, store, done, error) in &requests {
        if !matches!(phase.0, Phase::StoreLock) {
            continue;
        }
        if let Some(error) = error {
            commands
                .entity(entity)
                .insert((Failure(error.to_string()), PhaseState(Phase::Complete)));
        } else if done.is_some() {
            commands
                .entity(entity)
                .insert(PhaseState(Phase::CredentialLock));
        } else {
            let store = store.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                Ok::<_, String>(StoreLease {
                    _lease: store.execution.lease_async().await,
                })
            }));
        }
    }
}

type CredentialLockRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Credentials,
        Option<&'static CredentialLease>,
        Option<&'static TaskError<CredentialLease>>,
    ),
    (With<Active>, Idle),
>;

fn credential_lock(requests: CredentialLockRequests<'_, '_>, mut commands: Commands) {
    for (entity, phase, credentials, done, error) in &requests {
        if !matches!(phase.0, Phase::CredentialLock) {
            continue;
        }
        if let Some(error) = error {
            commands
                .entity(entity)
                .insert((Failure(error.to_string()), PhaseState(Phase::Complete)));
        } else if done.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::Manifest));
        } else {
            let access = credentials.0.access.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                access
                    .transaction()
                    .await
                    .map(|lease| CredentialLease { _lease: lease })
                    .map_err(|error| error.to_string())
            }));
        }
    }
}

fn read_manifest(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &ToolStore,
            Option<&McpConfigLoaded>,
            Option<&TaskError<McpConfigLoaded>>,
        ),
        (With<Active>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, phase, store, result, failure) in &requests {
        if !matches!(phase.0, Phase::Manifest) {
            continue;
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .remove::<TaskError<McpConfigLoaded>>()
                .insert((Failure(error.to_string()), PhaseState(Phase::Complete)));
        } else if let Some(loaded) = result {
            commands.entity(entity).remove::<McpConfigLoaded>().insert((
                Manifest(Some(loaded.0.clone())),
                PhaseState(Phase::Credential),
            ));
        } else {
            let config_dir = store.paths.config_dir().to_path_buf();
            commands.entity(entity).insert(IoTask::spawn(async move {
                McpConfigStore::at(&config_dir).read().map(McpConfigLoaded)
            }));
        }
    }
}

type ReadCredentialRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static Credentials,
        Option<&'static Credential>,
        Option<&'static TaskError<Credential>>,
    ),
    (With<Active>, Idle),
>;

fn read_credential(requests: ReadCredentialRequests<'_, '_>, mut commands: Commands) {
    for (entity, phase, source, credentials, done, error) in &requests {
        if !matches!(phase.0, Phase::Credential) {
            continue;
        }
        if let Some(error) = error {
            commands
                .entity(entity)
                .insert((Failure(error.to_string()), PhaseState(Phase::Complete)));
        } else if done.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::Prepare));
        } else {
            let id = source.id.clone();
            let storage = credentials.0.storage.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                storage
                    .load(&id)
                    .map(Credential)
                    .map_err(|error| error.to_string())
            }));
        }
    }
}

type PrepareRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static McpCatalogServer,
        &'static Manifest,
    ),
    (With<Active>, Idle),
>;

fn prepare(
    requests: PrepareRequests<'_, '_>,
    current: Query<Entity, With<McpCredentials>>,
    mut commands: Commands,
) {
    for (entity, phase, source, server, manifest) in &requests {
        if !matches!(phase.0, Phase::Prepare) {
            continue;
        }
        let configured = manifest
            .0
            .as_ref()
            .and_then(|manifest| manifest.servers.get(&source.id));
        let error = if current.single().ok() != Some(source.owner) {
            Some("MCP source Profile changed".into())
        } else {
            match configured {
                None => Some(format!("MCP server is not configured: {}", source.id)),
                Some(configured)
                    if !super::super::CatalogServerRule::from(server).owns_override(configured) =>
                {
                    Some(format!(
                        "MCP server ID is already managed by mcp.ron: {}",
                        source.id
                    ))
                }
                Some(_) => None,
            }
        };
        if let Some(error) = error {
            commands
                .entity(entity)
                .insert((Failure(error), PhaseState(Phase::Complete)));
        } else {
            commands
                .entity(entity)
                .insert(PhaseState(Phase::WriteManifest));
        }
    }
}
