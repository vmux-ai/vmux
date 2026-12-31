use std::error::Error;
use std::fmt;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use url::{Host, Origin, Url};
use vmux_ecs::{JobWake, Operation, OperationPolicy, OperationState};
use vmux_http::client::{Client, ClientConfig, ClientRequest, ClientResponse, RedirectPolicy};
use vmux_http::{HeaderName, HeaderValue};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};
use vmux_path::EnvText;
use zeroize::Zeroizing;

use crate::storage::installer::{PendingJobData, PendingJobFilter};

#[cfg(test)]
mod tests;

#[derive(Resource)]
struct RegisteredArtifactHttp;

pub struct ArtifactHttpPlugin;

impl Plugin for ArtifactHttpPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredArtifactHttp>() {
            return;
        }
        app.insert_resource(RegisteredArtifactHttp)
            .add_plugins((
                WorkerTaskPlugin::<GetOutcome>::default(),
                WorkerTaskPlugin::<LoopbackGetOutcome>::default(),
            ))
            .add_systems(
                Update,
                (submit_get, submit_loopback_get).in_set(JobSet::Submit),
            )
            .add_systems(
                PostUpdate,
                (cleanup_request::<Get>, cleanup_request::<LoopbackGet>).in_set(JobSet::Cleanup),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

fn cleanup_request<In: Component>(
    requests: Query<(Entity, &OperationState), (With<Operation>, With<In>)>,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<In>();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactHttpError {
    InvalidUrl(String),
    HttpsOriginRequired,
    OriginChanged,
    InvalidAuthorizationHeader,
}

impl fmt::Display for ArtifactHttpError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(detail) => formatter.write_str(detail),
            Self::HttpsOriginRequired => {
                formatter.write_str("HTTP authorization requires an HTTPS origin")
            }
            Self::OriginChanged => formatter.write_str("HTTP authorization origin changed"),
            Self::InvalidAuthorizationHeader => {
                formatter.write_str("HTTP authorization header is invalid")
            }
        }
    }
}

impl Error for ArtifactHttpError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpBytes(pub Option<Vec<u8>>);

#[derive(Clone)]
pub struct Authorization {
    token: Arc<Zeroizing<String>>,
    origin: Origin,
}

pub struct BearerTokenRequest<'a> {
    pub token: Zeroizing<String>,
    pub origin: &'a str,
}

#[derive(Clone, Copy)]
pub struct EnvAuthorizationRequest<'a> {
    pub variable: &'a str,
    pub origin: &'a str,
}

impl TryFrom<(Zeroizing<String>, Url)> for Authorization {
    type Error = ArtifactHttpError;

    fn try_from((token, origin): (Zeroizing<String>, Url)) -> Result<Self, Self::Error> {
        if origin.scheme() != "https" || origin.host_str().is_none() {
            return Err(ArtifactHttpError::HttpsOriginRequired);
        }
        Ok(Self {
            token: Arc::new(token),
            origin: origin.origin(),
        })
    }
}

impl TryFrom<BearerTokenRequest<'_>> for Option<Authorization> {
    type Error = ArtifactHttpError;

    fn try_from(request: BearerTokenRequest<'_>) -> Result<Self, Self::Error> {
        if request.token.trim().is_empty() {
            return Ok(None);
        }
        let origin = Url::parse(request.origin)
            .map_err(|error| ArtifactHttpError::InvalidUrl(error.to_string()))?;
        Authorization::try_from((request.token, origin)).map(Some)
    }
}

impl TryFrom<EnvAuthorizationRequest<'_>> for Option<Authorization> {
    type Error = ArtifactHttpError;

    fn try_from(request: EnvAuthorizationRequest<'_>) -> Result<Self, Self::Error> {
        let Some(token) = EnvText::from(request.variable).0 else {
            return Ok(None);
        };
        Self::try_from(BearerTokenRequest {
            token: Zeroizing::new(token),
            origin: request.origin,
        })
    }
}

struct AuthorizedRequest(ClientRequest);

impl TryFrom<(&Authorization, ClientRequest, &Url)> for AuthorizedRequest {
    type Error = ArtifactHttpError;

    fn try_from(
        (authorization, request, url): (&Authorization, ClientRequest, &Url),
    ) -> Result<Self, Self::Error> {
        if url.origin() != authorization.origin {
            return Err(ArtifactHttpError::OriginChanged);
        }
        let encoded = Zeroizing::new(format!("Bearer {}", authorization.token.as_str()));
        let mut value = HeaderValue::from_str(&encoded)
            .map_err(|_| ArtifactHttpError::InvalidAuthorizationHeader)?;
        value.set_sensitive(true);
        Ok(Self(ClientRequest::from((
            request,
            HeaderName::from_static("authorization"),
            value,
        ))))
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Get {
    pub url: String,
    pub limit: usize,
    pub authorization: Option<Authorization>,
}

#[derive(Component)]
pub struct GetOutcome(pub Result<HttpBytes, String>);

impl TryFrom<&Get> for ClientConfig {
    type Error = String;

    fn try_from(input: &Get) -> Result<Self, Self::Error> {
        let url = Url::parse(&input.url).map_err(|error| error.to_string())?;
        let origin = input
            .authorization
            .as_ref()
            .map(|authorization| authorization.origin.clone());
        Ok(Self {
            user_agent: Some("vmux".into()),
            timeout: Duration::from_secs(60),
            https_only: origin.is_some() || url.scheme() == "https",
            redirect: RedirectPolicy::Custom(Arc::new(move |previous, next| {
                if previous.len() >= 5 {
                    return Err("too many redirects".into());
                }
                if origin
                    .as_ref()
                    .is_some_and(|origin| next.origin() != *origin)
                {
                    return Err("HTTP authorization origin changed".into());
                }
                Ok(true)
            })),
            ..Default::default()
        })
    }
}

impl TryFrom<&Get> for ClientRequest {
    type Error = String;

    fn try_from(input: &Get) -> Result<Self, Self::Error> {
        let url = Url::parse(&input.url).map_err(|error| error.to_string())?;
        let request = Self::from(url.clone());
        match &input.authorization {
            Some(authorization) => AuthorizedRequest::try_from((authorization, request, &url))
                .map(|authorized| authorized.0)
                .map_err(|error| error.to_string()),
            None => Ok(request),
        }
    }
}

fn submit_get(
    pending: Query<PendingJobData<Get>, PendingJobFilter<GetOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        let entity = item.entity;
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(entity).try_remove::<Get>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |cancel: CancelToken| {
                let result = (|| {
                    if cancel.is_canceled() {
                        return Err("HTTP request canceled".into());
                    }
                    let client = Client::try_from(ClientConfig::try_from(&job)?)
                        .map_err(|error| error.to_string())?;
                    let mut response =
                        ClientResponse::try_from((&client, ClientRequest::try_from(&job)?))
                            .map_err(|error| error.to_string())?;
                    if response.status.is_client_error() || response.status.is_server_error() {
                        return Err(format!("HTTP {} for {}", response.status, response.url));
                    }
                    let limit = job.limit.min(64 * 1024 * 1024);
                    if response
                        .content_length
                        .is_some_and(|length| length > limit as u64)
                    {
                        return Err(format!("HTTP response exceeds {limit} bytes"));
                    }
                    let mut bytes = Vec::new();
                    let mut buffer = [0; 65536];
                    loop {
                        if cancel.is_canceled() {
                            return Err("HTTP request canceled".into());
                        }
                        let read = response
                            .read(&mut buffer)
                            .map_err(|error| error.to_string())?;
                        if read == 0 {
                            break;
                        }
                        if bytes.len().saturating_add(read) > limit {
                            return Err(format!("HTTP response exceeds {limit} bytes"));
                        }
                        bytes.extend_from_slice(&buffer[..read]);
                    }
                    Ok(HttpBytes(Some(bytes)))
                })();
                GetOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Get>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct LoopbackGet {
    pub url: String,
    pub limit: usize,
}

#[derive(Component)]
pub struct LoopbackGetOutcome(pub Result<HttpBytes, String>);

impl TryFrom<&LoopbackGet> for Url {
    type Error = String;

    fn try_from(input: &LoopbackGet) -> Result<Self, Self::Error> {
        let url = Self::parse(&input.url).map_err(|error| error.to_string())?;
        let loopback = matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && match url.host() {
                Some(Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
                Some(Host::Ipv4(ip)) => ip.is_loopback(),
                Some(Host::Ipv6(ip)) => ip.is_loopback(),
                None => false,
            };
        if !loopback {
            return Err("Loopback HTTP probe requires a loopback URL".into());
        }
        Ok(url)
    }
}

fn submit_loopback_get(
    pending: Query<PendingJobData<LoopbackGet>, PendingJobFilter<LoopbackGetOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        let entity = item.entity;
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(entity).try_remove::<LoopbackGet>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if cancel.is_canceled() {
                        return Err("HTTP request canceled".into());
                    }
                    let url = Url::try_from(&job)?;
                    let client = Client::try_from(ClientConfig {
                        user_agent: Some("vmux".into()),
                        redirect: RedirectPolicy::None,
                        timeout: Duration::from_secs(3),
                        ..Default::default()
                    })
                    .map_err(|error| error.to_string())?;
                    let mut response =
                        ClientResponse::try_from((&client, ClientRequest::from(url)))
                            .map_err(|error| error.to_string())?;
                    if response.status.is_client_error() || response.status.is_server_error() {
                        return Err(format!("HTTP {} for {}", response.status, response.url));
                    }
                    let limit = job.limit.min(64 * 1024 * 1024);
                    if response
                        .content_length
                        .is_some_and(|length| length > limit as u64)
                    {
                        return Err(format!("HTTP response exceeds {limit} bytes"));
                    }
                    let mut bytes = Vec::new();
                    let mut buffer = [0; 16384];
                    loop {
                        if cancel.is_canceled() {
                            return Err("HTTP request canceled".into());
                        }
                        let read = response
                            .read(&mut buffer)
                            .map_err(|error| error.to_string())?;
                        if read == 0 {
                            break;
                        }
                        if bytes.len().saturating_add(read) > limit {
                            return Err(format!("HTTP response exceeds {limit} bytes"));
                        }
                        bytes.extend_from_slice(&buffer[..read]);
                    }
                    Ok(HttpBytes(Some(bytes)))
                })();
                LoopbackGetOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<LoopbackGet>()
                .try_insert(OperationState::Running);
        }
    }
}
