use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AsyncIoTask, TaskError};
use vmux_profile::McpCredentials;
use vmux_profile::mcp_credentials::{McpCredentialTransactionFuture, McpCredentialsLoaded};

use super::super::auth::{Credentials, Source};
use super::super::{CatalogServerRule, McpCatalogServer};
use super::{ActiveIdle, Credential, CredentialLease, Failure, Manifest, Phase, PhaseState, Stage};
use crate::mcp_config::{McpConfigLoaded, McpConfigStore};
use vmux_tool::storage::StoreLease;
use vmux_tool::{LeaseAcquire, Store};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AcquirePhase {
    Lock,
    Load,
}

pub(super) struct AcquirePlugin;

impl Plugin for AcquirePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (AcquirePhase::Lock, AcquirePhase::Load)
                .chain()
                .in_set(Stage::Acquire),
        )
        .add_systems(
            Update,
            (store_lock, credential_lock)
                .chain()
                .in_set(AcquirePhase::Lock),
        )
        .add_systems(
            Update,
            (read_manifest, read_credential, prepare)
                .chain()
                .in_set(AcquirePhase::Load),
        );
    }
}

fn store_lock(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Store,
            Option<&StoreLease>,
            Option<&TaskError<StoreLease>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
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
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    Ok::<_, String>(StoreLease {
                        _lease: LeaseAcquire::from(&store.execution).await,
                    })
                }));
        }
    }
}

fn credential_lock(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Credentials,
            Option<&CredentialLease>,
            Option<&TaskError<CredentialLease>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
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
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    McpCredentialTransactionFuture::from(&access)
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
            &Store,
            Option<&McpConfigLoaded>,
            Option<&TaskError<McpConfigLoaded>>,
        ),
        ActiveIdle,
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
            let config_dir = store.paths.config_dir.to_path_buf();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    crate::ConfigFile::try_from(&McpConfigStore::from(config_dir.as_path()))
                        .map(McpConfigLoaded)
                }));
        }
    }
}

fn read_credential(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &Credentials,
            Option<&Credential>,
            Option<&TaskError<Credential>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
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
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    McpCredentialsLoaded::try_from((&storage, id.as_str()))
                        .map(|loaded| Credential(loaded.0))
                        .map_err(|error| error.to_string())
                }));
        }
    }
}

fn prepare(
    requests: Query<(Entity, &PhaseState, &Source, &McpCatalogServer, &Manifest), ActiveIdle>,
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
                Some(configured) if CatalogServerRule::from(server) != *configured => Some(
                    format!("MCP server ID is already managed by mcp.ron: {}", source.id),
                ),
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
