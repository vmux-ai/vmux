use bevy::prelude::*;
use vmux_ecs::profile::McpCredentials;
use vmux_ecs::{IoTask, TaskError};
use vmux_profile::mcp_credentials::McpOauthCredentials;

use super::super::{Cancellation, CatalogServerRule, McpCatalogServer};
use super::{
    AccountLookup, Active, CredentialLease, Credentials, Idle, OriginalCredential,
    OriginalManifest, Phase, PhaseState, PrimaryFailure, ProposedCredential, Source, Stage,
};
use crate::mcp_config::{McpConfigLoaded, McpConfigStore};
use crate::oauth::{AuthorizationServer, ClientRegistration, TokenResponse};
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
                original_manifest,
                original_credential,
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

fn original_manifest(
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
            let config_dir = store.paths.config_dir().to_path_buf();
            commands.entity(entity).insert(IoTask::spawn(async move {
                McpConfigStore::at(&config_dir).read().map(McpConfigLoaded)
            }));
        }
    }
}

type OriginalCredentialRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static Credentials,
        Option<&'static OriginalCredential>,
        Option<&'static TaskError<OriginalCredential>>,
    ),
    (With<Active>, Idle),
>;

fn original_credential(requests: OriginalCredentialRequests<'_, '_>, mut commands: Commands) {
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
            commands.entity(entity).insert(IoTask::spawn(async move {
                storage
                    .load(&id)
                    .map(OriginalCredential)
                    .map_err(|error| error.to_string())
            }));
        }
    }
}

type PrepareCommitRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static McpCatalogServer,
        &'static OriginalManifest,
        Option<&'static Cancellation>,
        Option<&'static AuthorizationServer>,
        Option<&'static ClientRegistration>,
        Option<&'static TokenResponse>,
        Option<&'static AccountLookup>,
    ),
    (With<Active>, Idle),
>;

fn prepare(
    requests: PrepareCommitRequests<'_, '_>,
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
        if cancellation.is_some_and(|c| c.0.load(std::sync::atomic::Ordering::Acquire)) {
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
            .is_some_and(|configured| !CatalogServerRule::from(server).owns_override(configured))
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
                expires_at: McpOauthCredentials::expires_at(token.expires_in),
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
