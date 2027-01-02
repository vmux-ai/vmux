use std::sync::atomic::Ordering;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use vmux_api::mcp::McpAuthorization;
use vmux_ecs::time::{Clock, Instant};
use vmux_ecs::{AsyncIoTask as Task, TaskError};

use super::super::{Cancellation, McpAuthorizationUrl, McpCatalogServer};
use super::{
    AccountLookup, ActiveIdle, CallbackState, Code, DevicePollOutcome, DevicePolling, Phase,
    PhaseState, Pkce, PrimaryFailure, Source, Stage,
};
use crate::mcp_proxy::{EnvValue, McpEnvConfig, ProcessMcpEnv};
use crate::oauth::{
    AuthorizationServer, CancelledWait, CancelledWaitDone, ClientRegistration, DeviceAuthorization,
    DevicePollOutcomeStep, DeviceToken, OauthAccount, OauthAuthorizationRequest,
    OauthAuthorizationUrl, OauthCallback as CallbackListener, OauthCallbackPoll,
    OauthCallbackPoller, OauthEndpointUrl, OauthTransport as Http, PkceChallenge, PkceVerifier,
    TokenExchangeRequest, TokenResponse,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum HandshakePhase {
    Authorize,
    Exchange,
}

pub(super) struct HandshakePlugin;

impl Plugin for HandshakePlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| McpEnvConfig::from(ProcessMcpEnv));
        app.configure_sets(
            Update,
            (HandshakePhase::Authorize, HandshakePhase::Exchange)
                .chain()
                .in_set(Stage::Handshake),
        )
        .add_systems(
            Update,
            (device_authorize, consent, callback)
                .chain()
                .in_set(HandshakePhase::Authorize),
        )
        .add_systems(
            Update,
            (device_poll, exchange, account)
                .chain()
                .in_set(HandshakePhase::Exchange),
        );
    }
}

fn device_authorize(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &McpCatalogServer,
            &Http,
            &AuthorizationServer,
            Option<&DeviceAuthorization>,
            Option<&TaskError<DeviceAuthorization>>,
        ),
        ActiveIdle,
    >,
    clock: Res<Clock>,
    env: Res<McpEnvConfig>,
    mut commands: Commands,
) {
    for (entity, phase, source, server, http, authorization, result, error) in &requests {
        if !matches!(phase.0, Phase::DeviceAuthorize) {
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        let client_id = server
            .client_id_env
            .as_deref()
            .and_then(|key| EnvValue::from((&*env, key)).0)
            .or_else(|| server.client_id.clone())
            .filter(|id| !id.trim().is_empty());
        if let Some(device) = result {
            let Some(client_id) = client_id else {
                commands.entity(entity).insert((
                    PrimaryFailure(
                        "This connector has no registered OAuth client ID in this build".into(),
                    ),
                    PhaseState(Phase::Complete),
                ));
                continue;
            };
            let url = match OauthEndpointUrl::try_from((
                &http.0,
                device.verification_uri.as_str(),
                "verification URI",
            )) {
                Ok(url) => url.0.to_string(),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((PrimaryFailure(error), PhaseState(Phase::Complete)));
                    continue;
                }
            };
            let interval = device.interval.unwrap_or(5).clamp(1, 900);
            let now = Instant::from(&*clock);
            let deadline = now + Duration::from_secs(device.expires_in.min(900));
            commands.entity(entity).insert((
                ClientRegistration {
                    client_id: client_id.clone(),
                    client_secret: None,
                },
                McpAuthorizationUrl {
                    generation: source.generation,
                    authorization: McpAuthorization {
                        url,
                        code: Some(device.user_code.clone()),
                    },
                },
                DevicePolling {
                    client_id,
                    device_code: device.device_code.clone(),
                    deadline,
                    next_poll: now
                        .checked_add(Duration::from_secs(interval))
                        .unwrap_or(deadline),
                    interval,
                },
                PhaseState(Phase::DevicePoll),
            ));
            continue;
        }
        let endpoint = authorization.device_authorization_endpoint.clone();
        let client = http.0.clone();
        let scopes = server.scopes.clone();
        commands.entity(entity).insert(Task::spawn(async move {
            let client_id = client_id.ok_or_else(|| {
                "This connector has no registered OAuth client ID in this build".to_string()
            })?;
            let endpoint = endpoint
                .ok_or_else(|| "Authorization server does not support device flow".to_string())?;
            DeviceAuthorization::try_from((
                &client,
                endpoint.as_str(),
                client_id.as_str(),
                scopes.as_slice(),
            ))
        }));
    }
}

fn consent(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Source,
            &McpCatalogServer,
            &Http,
            &AuthorizationServer,
            &ClientRegistration,
            &CallbackListener,
        ),
        ActiveIdle,
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (entity, phase, source, server, http, authorization, registration, callback) in &requests {
        if !matches!(phase.0, Phase::Consent) {
            continue;
        }
        let verifier = PkceVerifier(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ));
        let challenge = PkceChallenge::from(&verifier).0;
        let state = uuid::Uuid::new_v4().simple().to_string();
        let url = match OauthAuthorizationUrl::try_from(OauthAuthorizationRequest {
            client: &http.0,
            authorization,
            registration,
            redirect_uri: &callback.redirect,
            challenge: &challenge,
            state: &state,
            resource_url: &server.url,
            scopes: &server.scopes,
        }) {
            Ok(url) => url.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((PrimaryFailure(error), PhaseState(Phase::Complete)));
                continue;
            }
        };
        commands.entity(entity).insert((
            Pkce {
                verifier: verifier.0,
                deadline: Instant::from(&*clock) + Duration::from_secs(300),
            },
            CallbackState(state),
            McpAuthorizationUrl {
                generation: source.generation,
                authorization: McpAuthorization {
                    url: url.to_string(),
                    code: None,
                },
            },
            PhaseState(Phase::Callback),
        ));
    }
}

fn callback(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &CallbackListener,
            &Pkce,
            &CallbackState,
            Option<&Cancellation>,
            Option<&Code>,
            Option<&TaskError<Code>>,
        ),
        ActiveIdle,
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (entity, phase, callback, pkce, state, cancellation, result, error) in &requests {
        if !matches!(phase.0, Phase::Callback) {
            continue;
        }
        let failure = if cancellation.is_some_and(|c| c.0.load(Ordering::Acquire)) {
            Some("Authentication cancelled".into())
        } else if Instant::from(&*clock) >= pkce.deadline {
            Some("OAuth authorization timed out".into())
        } else {
            error.map(ToString::to_string)
        };
        if let Some(message) = failure {
            commands
                .entity(entity)
                .insert((PrimaryFailure(message), PhaseState(Phase::Complete)));
        } else if result.is_some_and(|result| result.0.is_some()) {
            commands.entity(entity).insert(PhaseState(Phase::Exchange));
        } else {
            let delay = result.map_or(Duration::ZERO, |_| Duration::from_millis(50));
            let poller = match OauthCallbackPoller::try_from(callback) {
                Ok(poller) => poller,
                Err(error) => {
                    commands.entity(entity).insert((
                        PrimaryFailure(error.to_string()),
                        PhaseState(Phase::Complete),
                    ));
                    continue;
                }
            };
            let state = state.clone();
            let cancellation = cancellation.cloned().unwrap_or_default();
            commands
                .entity(entity)
                .remove::<Code>()
                .insert(Task::spawn(async move {
                    CancelledWaitDone::try_from((
                        CancelledWait { duration: delay },
                        cancellation.0.as_ref(),
                    ))?;
                    OauthCallbackPoll::try_from((&poller, state.0.as_str()))
                        .map(|poll| Code(poll.0))
                }));
        }
    }
}

fn device_poll(
    mut requests: Query<
        (
            Entity,
            &PhaseState,
            &Http,
            &AuthorizationServer,
            &mut DevicePolling,
            Option<&Cancellation>,
            Option<&DevicePollOutcome>,
            Option<&TaskError<DevicePollOutcome>>,
        ),
        ActiveIdle,
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (entity, phase, http, authorization, mut polling, cancellation, outcome, error) in
        &mut requests
    {
        if !matches!(phase.0, Phase::DevicePoll) {
            continue;
        }
        if cancellation.is_some_and(|cancellation| cancellation.0.load(Ordering::Acquire)) {
            commands.entity(entity).insert((
                PrimaryFailure("Authentication cancelled".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if Instant::from(&*clock) >= polling.deadline {
            commands.entity(entity).insert((
                PrimaryFailure("Authentication timed out".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if let Some(error) = error {
            commands.entity(entity).insert((
                PrimaryFailure(error.to_string()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if let Some(outcome) = outcome {
            commands.entity(entity).remove::<DevicePollOutcome>();
            match DevicePollOutcomeStep::try_from((outcome.0.clone(), polling.interval)) {
                Ok(step) => {
                    polling.interval = step.next_interval;
                    if let Some(token) = step.token {
                        commands
                            .entity(entity)
                            .insert((token, PhaseState(Phase::Account)));
                        continue;
                    }
                    polling.next_poll = Instant::from(&*clock)
                        .checked_add(Duration::from_secs(polling.interval.clamp(1, 900)))
                        .unwrap_or(polling.deadline);
                }
                Err(message) => {
                    commands
                        .entity(entity)
                        .insert((PrimaryFailure(message), PhaseState(Phase::Complete)));
                    continue;
                }
            }
        }
        let now = Instant::from(&*clock);
        let wait = polling
            .next_poll
            .saturating_duration_since(now)
            .min(polling.deadline.saturating_duration_since(now));
        let (deadline, task_clock, client) = (polling.deadline, clock.clone(), http.0.clone());
        let (endpoint, client_id, device_code) = (
            authorization.token_endpoint.clone(),
            polling.client_id.clone(),
            polling.device_code.clone(),
        );
        let cancellation = cancellation.cloned().unwrap_or_default();
        commands.entity(entity).insert(Task::spawn(async move {
            CancelledWaitDone::try_from((
                CancelledWait { duration: wait },
                cancellation.0.as_ref(),
            ))?;
            if Instant::from(&*task_clock) >= deadline {
                return Err("Authentication timed out".to_string());
            }
            DeviceToken::try_from((
                &client,
                endpoint.as_str(),
                client_id.as_str(),
                device_code.as_str(),
            ))
            .map(DevicePollOutcome)
        }));
    }
}

fn exchange(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &Http,
            &AuthorizationServer,
            &ClientRegistration,
            &CallbackListener,
            &Pkce,
            &Code,
            &McpCatalogServer,
            Option<&TokenResponse>,
            Option<&TaskError<TokenResponse>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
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
            commands.entity(entity).insert(PhaseState(Phase::Account));
        } else {
            let (client, authorization, registration) =
                (http.0.clone(), authorization.clone(), registration.clone());
            let (redirect, verifier, resource) = (
                callback.redirect.clone(),
                pkce.verifier.clone(),
                server.url.clone(),
            );
            let Some(code) = code.0.as_ref().cloned() else {
                commands.entity(entity).insert((
                    PrimaryFailure("OAuth authorization code is unavailable".into()),
                    PhaseState(Phase::Complete),
                ));
                continue;
            };
            commands.entity(entity).insert(Task::spawn(async move {
                TokenResponse::try_from(TokenExchangeRequest {
                    client: &client,
                    endpoint: &authorization.token_endpoint,
                    registration: &registration,
                    code: &code,
                    verifier: &verifier,
                    redirect_uri: &redirect,
                    resource: &resource,
                })
            }));
        }
    }
}

fn account(
    requests: Query<
        (
            Entity,
            &PhaseState,
            &McpCatalogServer,
            &Http,
            &TokenResponse,
            Option<&AccountLookup>,
            Option<&TaskError<AccountLookup>>,
        ),
        ActiveIdle,
    >,
    mut commands: Commands,
) {
    for (entity, phase, server, http, token, result, error) in &requests {
        if !matches!(phase.0, Phase::Account) {
            continue;
        }
        let Some(endpoint) = server.account_endpoint.as_ref() else {
            commands.entity(entity).insert(PhaseState(Phase::StoreLock));
            continue;
        };
        if result.is_some() {
            commands.entity(entity).insert(PhaseState(Phase::StoreLock));
            continue;
        }
        if let Some(error) = error {
            warn!("Connector account lookup failed: {error}");
            commands
                .entity(entity)
                .insert((AccountLookup(None), PhaseState(Phase::StoreLock)));
            continue;
        }
        let (client, endpoint, access_token) =
            (http.0.clone(), endpoint.clone(), token.access_token.clone());
        commands.entity(entity).insert(Task::spawn(async move {
            OauthAccount::try_from((&client, endpoint.as_str(), access_token.as_str()))
                .map(|account| AccountLookup(account.0))
        }));
    }
}
