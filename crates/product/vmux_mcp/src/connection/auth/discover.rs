use bevy::prelude::*;
use vmux_ecs::{IoTask, TaskError};

use super::super::{CatalogServerRule, McpCatalogServer};
use super::{Active, Idle, Phase, PhaseState, PrimaryFailure, Stage};
use crate::mcp_config::{McpConfigLoaded, McpConfigStore};
use crate::oauth::{
    AuthorizationServer, ClientRegistration, OauthCallback as CallbackListener,
    OauthCallbackPoller, OauthClient, OauthDiscovery, OauthTransport as Http, ProtectedResource,
};
use vmux_tool::ToolStore;

pub(super) struct DiscoverPlugin;

impl Plugin for DiscoverPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (inspect, bind, client, protected, authorization, register)
                .chain()
                .in_set(Stage::Discover),
        );
    }
}

fn inspect(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &ToolStore,
            &McpCatalogServer,
            Option<&McpConfigLoaded>,
            Option<&TaskError<McpConfigLoaded>>,
        ),
        (With<Active>, Idle),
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
                .is_some_and(|configured| {
                    !CatalogServerRule::from(server).owns_override(configured)
                })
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
            let config_dir = vmux_tool::ToolStoreOps(store).config_dir().to_path_buf();
            commands.entity(entity).insert(IoTask::spawn(async move {
                McpConfigStore::at(&config_dir).read().map(McpConfigLoaded)
            }));
        }
    }
}

type BindRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        Option<&'static CallbackListener>,
        Option<&'static TaskError<CallbackListener>>,
    ),
    (With<Active>, Idle),
>;

fn bind(requests: BindRequests<'_, '_>, mut commands: Commands) {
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
            commands
                .entity(entity)
                .insert(IoTask::spawn(async { OauthCallbackPoller::bind() }));
        }
    }
}

type ClientRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        Option<&'static Http>,
        Option<&'static TaskError<Http>>,
    ),
    (With<Active>, Idle),
>;

fn client(requests: ClientRequests<'_, '_>, mut commands: Commands) {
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
            commands
                .entity(entity)
                .insert(IoTask::spawn(async { OauthClient::new().map(Http) }));
        }
    }
}

type ProtectedRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Http,
        &'static McpCatalogServer,
        Option<&'static ProtectedResource>,
        Option<&'static TaskError<ProtectedResource>>,
    ),
    (With<Active>, Idle),
>;

fn protected(requests: ProtectedRequests<'_, '_>, mut commands: Commands) {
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
            commands.entity(entity).insert(IoTask::spawn(async move {
                OauthDiscovery { client }.discover_protected(&resource)
            }));
        }
    }
}

type AuthorizationRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Http,
        &'static ProtectedResource,
        Option<&'static AuthorizationServer>,
        Option<&'static TaskError<AuthorizationServer>>,
    ),
    (With<Active>, Idle),
>;

fn authorization(requests: AuthorizationRequests<'_, '_>, mut commands: Commands) {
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
        commands.entity(entity).insert(IoTask::spawn(async move {
            OauthDiscovery { client }.discover_authorization(&issuer)
        }));
    }
}

type RegisterRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Http,
        &'static AuthorizationServer,
        &'static CallbackListener,
        Option<&'static ClientRegistration>,
        Option<&'static TaskError<ClientRegistration>>,
    ),
    (With<Active>, Idle),
>;

fn register(requests: RegisterRequests<'_, '_>, mut commands: Commands) {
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
            commands.entity(entity).insert(IoTask::spawn(async move {
                OauthDiscovery { client }.register(&authorization, &redirect)
            }));
        }
    }
}
