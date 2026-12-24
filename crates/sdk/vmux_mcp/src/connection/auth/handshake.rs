use std::time::Duration;

use bevy::prelude::*;
use vmux_api::mcp::McpAuthorization;
use vmux_ecs::time::Clock;
use vmux_ecs::{IoTask, TaskError};

use super::super::{Cancellation, McpAuthorizationUrl, McpCatalogServer};
use super::{
    AccountLookup, Active, CallbackState, Code, DevicePollOutcome, DevicePolling, Idle, Phase,
    PhaseState, Pkce, PrimaryFailure, Source, Stage,
};
use crate::oauth::{
    AuthorizationServer, CancelledWait, ClientRegistration, DeviceAuthorization, DevicePollStep,
    OauthCallback as CallbackListener, OauthCallbackPoller, OauthDeviceClient, OauthDiscovery,
    OauthTokenClient, OauthTransport as Http, PkceVerifier, TokenResponse,
};

pub(super) struct HandshakePlugin;

impl Plugin for HandshakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                device_authorize,
                consent,
                callback,
                device_poll,
                exchange,
                account,
            )
                .chain()
                .in_set(Stage::Handshake),
        );
    }
}

type DeviceAuthorizeRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Source,
        &'static McpCatalogServer,
        &'static Http,
        &'static AuthorizationServer,
        Option<&'static DeviceAuthorization>,
        Option<&'static TaskError<DeviceAuthorization>>,
    ),
    (With<Active>, Idle),
>;

fn device_authorize(
    requests: DeviceAuthorizeRequests<'_, '_>,
    clock: Res<Clock>,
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
            .and_then(|key| std::env::var(key).ok())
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
            let url = match http
                .0
                .endpoint_url(&device.verification_uri, "verification URI")
            {
                Ok(url) => url.to_string(),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((PrimaryFailure(error), PhaseState(Phase::Complete)));
                    continue;
                }
            };
            let interval = device.interval.unwrap_or(5).clamp(1, 900);
            let now = clock.now();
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
        commands.entity(entity).insert(IoTask::spawn(async move {
            let client_id = client_id.ok_or_else(|| {
                "This connector has no registered OAuth client ID in this build".to_string()
            })?;
            let endpoint = endpoint
                .ok_or_else(|| "Authorization server does not support device flow".to_string())?;
            OauthDeviceClient { client }.device_authorize(&endpoint, &client_id, &scopes)
        }));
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
        &'static Http,
        &'static AuthorizationServer,
        &'static ClientRegistration,
        &'static CallbackListener,
    ),
    (With<Active>, Idle),
>;

fn consent(requests: ConsentRequests<'_, '_>, clock: Res<Clock>, mut commands: Commands) {
    for (entity, phase, source, server, http, authorization, registration, callback) in &requests {
        if !matches!(phase.0, Phase::Consent) {
            continue;
        }
        let verifier = PkceVerifier(format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ));
        let challenge = verifier.challenge();
        let state = uuid::Uuid::new_v4().simple().to_string();
        let url = match (OauthDiscovery {
            client: http.0.clone(),
        })
        .authorization_url(
            authorization,
            registration,
            &callback.redirect,
            &challenge,
            &state,
            &server.url,
            &server.scopes,
        ) {
            Ok(url) => url,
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
                deadline: clock.now() + Duration::from_secs(300),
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

type CallbackRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static CallbackListener,
        &'static Pkce,
        &'static CallbackState,
        Option<&'static Cancellation>,
        Option<&'static Code>,
        Option<&'static TaskError<Code>>,
    ),
    (With<Active>, Idle),
>;

fn callback(requests: CallbackRequests<'_, '_>, clock: Res<Clock>, mut commands: Commands) {
    for (entity, phase, callback, pkce, state, cancellation, result, error) in &requests {
        if !matches!(phase.0, Phase::Callback) {
            continue;
        }
        if cancellation
            .is_some_and(|cancellation| cancellation.0.load(std::sync::atomic::Ordering::Acquire))
        {
            commands.entity(entity).insert((
                PrimaryFailure("Authentication cancelled".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if clock.now() >= pkce.deadline {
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
                .insert(IoTask::spawn(async move {
                    CancelledWait { duration: delay }.run(&cancellation.0)?;
                    poller.receive_once(&state.0).map(Code)
                }));
        }
    }
}

type DevicePollRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static Http,
        &'static AuthorizationServer,
        &'static mut DevicePolling,
        Option<&'static Cancellation>,
        Option<&'static DevicePollOutcome>,
        Option<&'static TaskError<DevicePollOutcome>>,
    ),
    (With<Active>, Idle),
>;

fn device_poll(
    mut requests: DevicePollRequests<'_, '_>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (entity, phase, http, authorization, mut polling, cancellation, outcome, error) in
        &mut requests
    {
        if !matches!(phase.0, Phase::DevicePoll) {
            continue;
        }
        if cancellation
            .is_some_and(|cancellation| cancellation.0.load(std::sync::atomic::Ordering::Acquire))
        {
            commands.entity(entity).insert((
                PrimaryFailure("Authentication cancelled".into()),
                PhaseState(Phase::Complete),
            ));
            continue;
        }
        if clock.now() >= polling.deadline {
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
            match DevicePollStep(outcome.0.clone()).advance(&mut polling.interval) {
                Ok(Some(token)) => {
                    commands
                        .entity(entity)
                        .insert((token, PhaseState(Phase::Account)));
                    continue;
                }
                Ok(None) => {
                    polling.next_poll = clock
                        .now()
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
        let now = clock.now();
        let wait = polling
            .next_poll
            .saturating_duration_since(now)
            .min(polling.deadline.saturating_duration_since(now));
        let deadline = polling.deadline;
        let task_clock = clock.clone();
        let client = http.0.clone();
        let endpoint = authorization.token_endpoint.clone();
        let client_id = polling.client_id.clone();
        let device_code = polling.device_code.clone();
        let cancellation = cancellation.cloned().unwrap_or_default();
        commands.entity(entity).insert(IoTask::spawn(async move {
            CancelledWait { duration: wait }.run(&cancellation.0)?;
            if task_clock.now() >= deadline {
                return Err("Authentication timed out".to_string());
            }
            OauthDeviceClient { client }
                .device_poll(&endpoint, &client_id, &device_code)
                .map(DevicePollOutcome)
        }));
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
            commands.entity(entity).insert(PhaseState(Phase::Account));
        } else {
            let client = http.0.clone();
            let authorization = authorization.clone();
            let registration = registration.clone();
            let redirect = callback.redirect.clone();
            let verifier = pkce.verifier.clone();
            let Some(code) = code.0.as_ref().cloned() else {
                commands.entity(entity).insert((
                    PrimaryFailure("OAuth authorization code is unavailable".into()),
                    PhaseState(Phase::Complete),
                ));
                continue;
            };
            let resource = server.url.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                OauthTokenClient { client }.exchange(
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

type AccountRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PhaseState,
        &'static McpCatalogServer,
        &'static Http,
        &'static TokenResponse,
        Option<&'static AccountLookup>,
        Option<&'static TaskError<AccountLookup>>,
    ),
    (With<Active>, Idle),
>;

fn account(requests: AccountRequests<'_, '_>, mut commands: Commands) {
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
        let client = http.0.clone();
        let endpoint = endpoint.clone();
        let access_token = token.access_token.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            OauthDeviceClient { client }
                .fetch_account(&endpoint, &access_token)
                .map(AccountLookup)
        }));
    }
}
