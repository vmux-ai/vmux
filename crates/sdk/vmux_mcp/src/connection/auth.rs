use super::{Cancellation, McpCatalogServer, McpCompletion, PendingMcpOperation};
use crate::mcp_config::ConfigFile;
use crate::mcp_config::{McpConfigLoaded, McpConfigWritten};
use crate::oauth::{
    AuthorizationServer, ClientRegistration, DeviceAuthorization, DeviceToken,
    OauthCallback as CallbackListener, OauthTransport as Http, ProtectedResource, TokenResponse,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use std::sync::atomic::Ordering;
use std::time::Instant;
pub(super) use vmux_ecs::Active;
use vmux_ecs::{AsyncIoTask, AsyncIoTaskPlugin, AsyncIoTaskSet, EntityTarget, OperationCompleted};
use vmux_profile::McpCredentials;
use vmux_profile::mcp_credentials::{McpCredentialTransaction, McpOauthCredentials};
use vmux_tool::Store;
use vmux_tool::storage::StoreLease;

mod acquire;
mod commit;
mod discover;
mod handshake;
#[cfg(test)]
mod tests;

pub(super) struct AuthPlugin;

impl Plugin for AuthPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            (
                AsyncIoTaskPlugin::<StoreLease>::default(),
                AsyncIoTaskPlugin::<CallbackListener>::default(),
                AsyncIoTaskPlugin::<Http>::default(),
                AsyncIoTaskPlugin::<ProtectedResource>::default(),
                AsyncIoTaskPlugin::<AuthorizationServer>::default(),
                AsyncIoTaskPlugin::<ClientRegistration>::default(),
                AsyncIoTaskPlugin::<Code>::default(),
                AsyncIoTaskPlugin::<TokenResponse>::default(),
                AsyncIoTaskPlugin::<CredentialLease>::default(),
                AsyncIoTaskPlugin::<OriginalCredential>::default(),
                AsyncIoTaskPlugin::<CredentialWritten>::default(),
                AsyncIoTaskPlugin::<CredentialRestored>::default(),
            ),
            (
                AsyncIoTaskPlugin::<DeviceAuthorization>::default(),
                AsyncIoTaskPlugin::<DevicePollOutcome>::default(),
                AsyncIoTaskPlugin::<AccountLookup>::default(),
                AsyncIoTaskPlugin::<McpConfigLoaded>::default(),
                AsyncIoTaskPlugin::<McpConfigWritten>::default(),
            ),
            discover::DiscoverPlugin,
            handshake::HandshakePlugin,
            acquire::AcquirePlugin,
            commit::CommitPlugin,
        ))
        .configure_sets(Update, AsyncIoTaskSet::all().before(AuthSet))
        .configure_sets(
            Update,
            (
                Stage::Discover,
                Stage::Handshake,
                Stage::Acquire,
                Stage::Commit,
            )
                .chain()
                .in_set(AuthSet),
        )
        .add_systems(Update, (begin, cancel_active).chain().before(AuthSet));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    Discover,
    Handshake,
    Acquire,
    Commit,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct AuthSet;

#[derive(Component, Clone)]
pub(super) struct Credentials(pub(super) McpCredentials);

#[derive(Component, Clone)]
pub(super) struct Source {
    pub(super) generation: u64,
    pub(super) id: String,
    pub(super) owner: Entity,
    pub(super) disconnect: bool,
}

#[derive(Component)]
struct PhaseState(Phase);

enum Phase {
    Inspect,
    Bind,
    Client,
    Protected,
    Authorization,
    Register,
    DeviceAuthorize,
    Consent,
    Callback,
    DevicePoll,
    Exchange,
    Account,
    StoreLock,
    CredentialLock,
    OriginalManifest,
    OriginalCredential,
    Prepare,
    CredentialWrite,
    ManifestWrite,
    CredentialRollback,
    ManifestRollback,
    Complete,
}

#[derive(QueryFilter)]
pub(super) struct ActiveIdle {
    _active: With<Active>,
    _callback: Without<AsyncIoTask<CallbackListener>>,
    _http: Without<AsyncIoTask<Http>>,
    _protected: Without<AsyncIoTask<ProtectedResource>>,
    _auth_server: Without<AsyncIoTask<AuthorizationServer>>,
    _registration: Without<AsyncIoTask<ClientRegistration>>,
    _code: Without<AsyncIoTask<Code>>,
    _token: Without<AsyncIoTask<TokenResponse>>,
    _store_lease: Without<AsyncIoTask<StoreLease>>,
    _cred_lease: Without<AsyncIoTask<CredentialLease>>,
    _original_cred: Without<AsyncIoTask<OriginalCredential>>,
    _cred_written: Without<AsyncIoTask<CredentialWritten>>,
    _cred_restored: Without<AsyncIoTask<CredentialRestored>>,
    _device_auth: Without<AsyncIoTask<DeviceAuthorization>>,
    _device_poll: Without<AsyncIoTask<DevicePollOutcome>>,
    _account: Without<AsyncIoTask<AccountLookup>>,
    _config_loaded: Without<AsyncIoTask<McpConfigLoaded>>,
    _config_written: Without<AsyncIoTask<McpConfigWritten>>,
}

#[derive(Component)]
struct PrimaryFailure(String);

fn begin(
    requests: Query<
        (
            Entity,
            &PendingMcpOperation,
            &EntityTarget<McpCatalogServer>,
        ),
        Without<Active>,
    >,
    servers: Query<&McpCatalogServer>,
    credentials: Query<(
        Entity,
        &McpCredentials,
        Option<&vmux_profile::ProfileDirectories>,
    )>,
    mut commands: Commands,
) {
    for (entity, request, server) in &requests {
        if request.disconnect {
            continue;
        }
        let resolved = match (
            credentials
                .single()
                .ok()
                .filter(|(owner, _, _)| request.owner == *owner),
            servers
                .get(vmux_ecs::EntityTargetOps(*server).entity())
                .ok(),
        ) {
            (None, _) => Err("MCP source Profile changed"),
            (_, None) => Err("MCP server is no longer available"),
            (Some(current), Some(selected)) => Ok((current, selected)),
        };
        let ((owner, credentials, directories), server) = match resolved {
            Ok(resolved) => resolved,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<PendingMcpOperation>()
                    .insert(McpCompletion {
                        id: request.id.clone(),
                        disconnect: request.disconnect,
                        success: false,
                        message: error.into(),
                    });
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error.into()),
                });
                continue;
            }
        };
        let store = match directories {
            Some(paths) => Store::new(paths.0.config(), paths.0.home()),
            None => Store::current(),
        };
        commands
            .entity(entity)
            .remove::<PendingMcpOperation>()
            .insert((
                Active,
                Source {
                    generation: request.generation,
                    id: request.id.clone(),
                    owner,
                    disconnect: request.disconnect,
                },
                server.clone(),
                Credentials(credentials.clone()),
                store,
                PhaseState(Phase::Inspect),
            ));
    }
}

fn cancel_active(
    requests: Query<(Entity, &PhaseState, &Cancellation), ActiveIdle>,
    mut commands: Commands,
) {
    for (entity, phase, cancellation) in &requests {
        if !cancellation.0.load(Ordering::Acquire) {
            continue;
        }
        if matches!(
            phase.0,
            Phase::Inspect
                | Phase::Bind
                | Phase::Client
                | Phase::Protected
                | Phase::Authorization
                | Phase::Register
                | Phase::DeviceAuthorize
                | Phase::Consent
                | Phase::Callback
                | Phase::DevicePoll
                | Phase::Exchange
                | Phase::Account
                | Phase::StoreLock
                | Phase::CredentialLock
                | Phase::OriginalManifest
                | Phase::OriginalCredential
                | Phase::Prepare
        ) {
            commands.entity(entity).insert((
                PrimaryFailure("Authentication cancelled".into()),
                PhaseState(Phase::Complete),
            ));
        }
    }
}

#[derive(Component)]
struct Pkce {
    verifier: String,
    deadline: Instant,
}

#[derive(Component)]
struct DevicePolling {
    client_id: String,
    device_code: String,
    deadline: Instant,
    next_poll: Instant,
    interval: u64,
}

#[derive(Component)]
struct DevicePollOutcome(DeviceToken);

#[derive(Component)]
struct AccountLookup(Option<String>);

#[derive(Component, Clone)]
pub(super) struct CallbackState(pub(super) String);

#[derive(Component)]
struct Code(Option<String>);

#[derive(Component)]
struct CredentialLease {
    _lease: McpCredentialTransaction,
}
#[derive(Component)]
struct OriginalManifest(Option<ConfigFile>);
#[derive(Component)]
struct OriginalCredential(Option<McpOauthCredentials>);
#[derive(Component)]
struct CredentialWritten;
#[derive(Component)]
struct CredentialRestored;

#[derive(Component, Clone)]
struct ProposedCredential(McpOauthCredentials);
