use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AsyncIoTask, TaskError};

use super::super::{CatalogServerRule, McpCatalogServer};
use super::{ActiveIdle, Phase, PhaseState, PrimaryFailure, Stage};
use crate::mcp_config::{McpConfigLoaded, McpConfigStore};
use crate::oauth::{
    AuthorizationServer, ClientRegistration, OauthCallback as CallbackListener, OauthClient,
    OauthTransport as Http, ProtectedResource,
};
use vmux_tool::Store;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum DiscoverPhase {
    Setup,
    Metadata,
}

pub(super) struct DiscoverPlugin;

impl Plugin for DiscoverPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (DiscoverPhase::Setup, DiscoverPhase::Metadata)
                .chain()
                .in_set(Stage::Discover),
        )
        .add_systems(
            Update,
            (inspect, bind, client).chain().in_set(DiscoverPhase::Setup),
        )
        .add_systems(
            Update,
            (protected, authorization, register)
                .chain()
                .in_set(DiscoverPhase::Metadata),
        );
    }
}

fn inspect(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Store,
            &McpCatalogServer,
            Option<&McpConfigLoaded>,
            Option<&TaskError<McpConfigLoaded>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, store, server, result, failure) in &requests {
        if !matches!(phase.0, Phase::Inspect) {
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
            let error = loaded
                .0
                .servers
                .get(&server.id)
                .is_some_and(|configured| CatalogServerRule::from(server) != *configured)
                .then(|| format!("MCP server ID is already managed by mcp.ron: {}", server.id));
            commands.entity(entity).remove::<McpConfigLoaded>();
            if let Some(error) = error {
                commands
                    .entity(entity)
                    .insert((PrimaryFailure(error), PhaseState(Phase::Complete)));
            } else {
                commands.entity(entity).insert(PhaseState(Phase::Bind));
            }
        } else {
            let config_dir = store.paths.config_dir().to_path_buf();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    crate::ConfigFile::try_from(&McpConfigStore::from(config_dir.as_path()))
                        .map(McpConfigLoaded)
                }));
        }
    }
}

fn bind(
    requests: Query<
        (
            Entity,
            &PhaseState,
            Option<&CallbackListener>,
            Option<&TaskError<CallbackListener>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, result, error) in &requests {
        if !matches!(phase.0, Phase::Bind) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::Client));
        } else {
            commands.entity(entity).insert(AsyncIoTask::spawn(async {
                crate::oauth::OauthCallback::try_from(())
            }));
        }
    }
}

fn client(
    requests: Query<(Entity, &PhaseState, Option<&Http>, Option<&TaskError<Http>>), ActiveIdle>,
    mut commands: Commands,
) {
    for (entity, phase, result, error) in &requests {
        if !matches!(phase.0, Phase::Client) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::Protected));
        } else {
            commands.entity(entity).insert(AsyncIoTask::spawn(async {
                OauthClient::try_from(()).map(Http)
            }));
        }
    }
}

fn protected(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Http,
            &McpCatalogServer,
            Option<&ProtectedResource>,
            Option<&TaskError<ProtectedResource>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, http, server, result, error) in &requests {
        if !matches!(phase.0, Phase::Protected) {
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
                .insert(PhaseState(Phase::Authorization));
        } else {
            let client = http.0.clone();
            let resource = server.url.clone();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    ProtectedResource::try_from((&client, resource.as_str()))
                }));
        }
    }
}

fn authorization(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Http,
            &ProtectedResource,
            Option<&AuthorizationServer>,
            Option<&TaskError<AuthorizationServer>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, http, protected, result, error) in &requests {
        if !matches!(phase.0, Phase::Authorization) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if let Some(authorization) = result {
            let next = if authorization.registration_endpoint.is_some() {
                Phase::Register
            } else {
                Phase::DeviceAuthorize
            };
            commands.entity(entity).insert(PhaseState(next));
            continue;
        }
        let Some(issuer) = protected.authorization_servers.first() else {
            commands.entity(entity).insert((
                PrimaryFailure("MCP server did not advertise an authorization server".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        };
        let issuer = issuer.clone();
        let client = http.0.clone();
        commands
            .entity(entity)
            .insert(AsyncIoTask::spawn(async move {
                AuthorizationServer::try_from((&client, issuer.as_str()))
            }));
    }
}

fn register(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Http,
            &AuthorizationServer,
            &CallbackListener,
            Option<&ClientRegistration>,
            Option<&TaskError<ClientRegistration>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, http, authorization, callback, result, error) in &requests {
        if !matches!(phase.0, Phase::Register) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::Consent));
        } else {
            let client = http.0.clone();
            let authorization = authorization.clone();
            let redirect = callback.redirect.clone();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    ClientRegistration::try_from((&client, &authorization, redirect.as_str()))
                }));
        }
    }
}
