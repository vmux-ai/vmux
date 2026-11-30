use std::time::{Duration, Instant};

use bevy::prelude::*;
use ring::digest::{SHA256, digest};
use vmux_ecs::{IoTask, TaskError};

use super::super::transport::{
    AuthorizationServer, ClientRegistration, Http, McpCallback as CallbackListener, TokenResponse,
};
use super::super::{McpAuthorizationUrl, McpCatalogServer};
use super::{
    Active, CallbackState, Code, Idle, Phase, PhaseState, Pkce, PrimaryFailure, Source, Stage,
};

pub(super) struct HandshakePlugin;

impl Plugin for HandshakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (consent, callback, exchange)
                .chain()
                .in_set(Stage::Handshake),
        );
    }
}

type ConsentRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static McpCatalogServer,
        &'static AuthorizationServer,
        &'static ClientRegistration,
        &'static CallbackListener,
    ),
    (With<Active>, Idle),
>;

fn consent(requests: ConsentRequests<'_, '_>, mut commands: Commands) {
    for (entity, phase, source, server, authorization, registration, callback) in &requests {
        if !matches!(phase.0, Phase::Consent) {
            continue;
        }
        let verifier = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let challenge = Pkce::encode_challenge(digest(&SHA256, verifier.as_bytes()).as_ref());
        let state = uuid::Uuid::new_v4().simple().to_string();
        let mut url = match Http::https_url(
            &authorization.authorization_endpoint,
            "OAuth authorization endpoint",
        ) {
            Ok(url) => url,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((PrimaryFailure(error), PhaseState(Phase::Complete)));
                continue;
            }
        };
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &registration.client_id)
            .append_pair("redirect_uri", &callback.redirect)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", &server.url)
            .append_pair("scope", &server.scopes.join(" "));
        commands.entity(entity).insert((
            Pkce {
                verifier,
                deadline: Instant::now() + Duration::from_secs(300),
            },
            CallbackState(state),
            McpAuthorizationUrl {
                generation: source.generation,
                url: url.to_string(),
            },
            PhaseState(Phase::Callback),
        ));
    }
}

type CallbackRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static CallbackListener,
        &'static Pkce,
        &'static CallbackState,
        Option<&'static Code>,
        Option<&'static TaskError<Code>>,
    ),
    (With<Active>, Idle),
>;

fn callback(requests: CallbackRequests<'_, '_>, mut commands: Commands) {
    for (entity, phase, callback, pkce, state, result, error) in &requests {
        if !matches!(phase.0, Phase::Callback) {
            continue;
        }
        if Instant::now() >= pkce.deadline {
            commands.entity(entity).insert((
                PrimaryFailure("OAuth authorization timed out".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some_and(|result| result.0.is_some()) {
            commands.entity(entity).insert(PhaseState(Phase::Exchange));
        } else {
            let delay = if result.is_some() {
                Duration::from_millis(50)
            } else {
                Duration::ZERO
            };
            let listener = match callback.try_clone() {
                Ok(listener) => listener,
                Err(error) => {
                    commands.entity(entity).insert((
                        PrimaryFailure(error.to_string()),
                        PhaseState(Phase::Complete),
                    ));
                    continue;
                }
            };
            let state = state.clone();
            commands
                .entity(entity)
                .remove::<Code>()
                .insert(IoTask::spawn(async move {
                    std::thread::sleep(delay);
                    listener.receive_once(&state).map(Code)
                }));
        }
    }
}

type ExchangeRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Http,
        &'static AuthorizationServer,
        &'static ClientRegistration,
        &'static CallbackListener,
        &'static Pkce,
        &'static Code,
        &'static McpCatalogServer,
        Option<&'static TokenResponse>,
        Option<&'static TaskError<TokenResponse>>,
    ),
    (With<Active>, Idle),
>;

fn exchange(requests: ExchangeRequests<'_, '_>, mut commands: Commands) {
    for (
        entity,
        phase,
        http,
        authorization,
        registration,
        callback,
        pkce,
        code,
        server,
        result,
        error,
    ) in &requests
    {
        if !matches!(phase.0, Phase::Exchange) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
        } else if result.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::StoreLock));
        } else {
            let http = http.clone();
            let authorization = authorization.clone();
            let registration = registration.clone();
            let redirect = callback.redirect.clone();
            let verifier = pkce.verifier.clone();
            let code = code.0.as_ref().unwrap().clone();
            let resource = server.url.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                http.exchange(
                    &authorization.token_endpoint,
                    &registration,
                    &code,
                    &verifier,
                    &redirect,
                    &resource,
                )
            }));
        }
    }
}
