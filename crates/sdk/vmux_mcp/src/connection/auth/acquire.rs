use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AsyncIoTask, TaskError};
use vmux_profile::McpCredentials;
use vmux_profile::mcp_credentials::{
    McpCredentialTransactionFuture, McpCredentialsLoaded, McpOauthCredentials, McpTokenExpiry,
};

use super::super::{Cancellation, CatalogServerRule, McpCatalogServer};
use super::{
    AccountLookup, ActiveIdle, CredentialLease, Credentials, OriginalCredential, OriginalManifest,
    Phase, PhaseState, PrimaryFailure, ProposedCredential, Source, Stage,
};
use crate::mcp_config::{McpConfigLoaded, McpConfigStore};
use crate::oauth::{AuthorizationServer, ClientRegistration, TokenResponse};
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
            (original_manifest, original_credential, prepare)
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
    for (entity, phase, store, result, error) in &requests {
        if !matches!(phase.0, Phase::StoreLock) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some() {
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
    for (entity, phase, credentials, result, error) in &requests {
        if !matches!(phase.0, Phase::CredentialLock) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some() {
            commands
                .entity(entity)
                .insert(PhaseState(Phase::OriginalManifest));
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

fn original_manifest(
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
        if !matches!(phase.0, Phase::OriginalManifest) {
            continue;
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .remove::<TaskError<McpConfigLoaded>>()
                .insert((
                    PrimaryFailure(error.to_string()),
                    PhaseState(Phase::Complete),
                ));
        } else if let Some(loaded) = result {
            commands.entity(entity).remove::<McpConfigLoaded>().insert((
                OriginalManifest(Some(loaded.0.clone())),
                PhaseState(Phase::OriginalCredential),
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

fn original_credential(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &Credentials,
            Option<&OriginalCredential>,
            Option<&TaskError<OriginalCredential>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, source, credentials, result, error) in &requests {
        if !matches!(phase.0, Phase::OriginalCredential) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::Prepare));
        } else {
            let id = source.id.clone();
            let storage = credentials.0.storage.clone();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    McpCredentialsLoaded::try_from((&storage, id.as_str()))
                        .map(|loaded| OriginalCredential(loaded.0))
                        .map_err(|error| error.to_string())
                }));
        }
    }
}

fn prepare(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &McpCatalogServer,
            &OriginalManifest,
            Option<&Cancellation>,
            Option<&AuthorizationServer>,
            Option<&ClientRegistration>,
            Option<&TokenResponse>,
            Option<&AccountLookup>,
        ),
        ActiveIdle,
    >,
    current: Query<Entity, With<McpCredentials>>,
    mut commands: Commands,
) {
    for (
        entity,
        phase,
        source,
        server,
        original,
        cancellation,
        authorization,
        registration,
        token,
        account,
    ) in &requests
    {
        if !matches!(phase.0, Phase::Prepare) {
            continue;
        }
        if cancellation.is_some_and(|c| c.0.load(Ordering::Acquire)) {
            commands.entity(entity).insert((
                PrimaryFailure("Authentication cancelled".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if current.single().ok() != Some(source.owner) {
            commands.entity(entity).insert((
                PrimaryFailure("MCP source Profile changed".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        let Some(original) = original.0.as_ref() else {
            commands.entity(entity).insert((
                PrimaryFailure("MCP configuration was not loaded".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        };
        if original
            .servers
            .get(&source.id)
            .is_some_and(|configured| CatalogServerRule::from(server) != *configured)
        {
            commands.entity(entity).insert((
                PrimaryFailure(format!(
                    "MCP server ID is already managed by mcp.ron: {}",
                    source.id
                )),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        let (Some(authorization), Some(registration), Some(token)) =
            (authorization, registration, token)
        else {
            continue;
        };
        commands.entity(entity).insert((
            ProposedCredential(McpOauthCredentials {
                account: account.and_then(|account| account.0.clone()),
                token_endpoint: authorization.token_endpoint.clone(),
                client_id: registration.client_id.clone(),
                client_secret: registration.client_secret.clone(),
                access_token: token.access_token.clone(),
                refresh_token: token.refresh_token.clone(),
                expires_at: McpTokenExpiry::from(token.expires_in).0,
                scope: token
                    .scope
                    .clone()
                    .unwrap_or_else(|| server.scopes.join(" ")),
                resource: server.url.clone(),
            }),
            PhaseState(Phase::CredentialWrite),
        ));
    }
}
