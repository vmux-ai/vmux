use std::fmt;
use std::io::Read;
use std::sync::Arc;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, OperationPolicy, OperationState};
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest, RedirectPolicy};
use vmux_http::{HeaderName, HeaderValue};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, JobSet, Lane};
use zeroize::Zeroizing;

use crate::storage::{CleanupJobData, CleanupJobFilter, PendingJobData, PendingJobFilter};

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
                BlockingTaskPlugin::<GetOutcome>::default(),
                BlockingTaskPlugin::<LoopbackGetOutcome>::default(),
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
    requests: Query<CleanupJobData, CleanupJobFilter<In>>,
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

impl std::error::Error for ArtifactHttpError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpBytes(pub Option<Vec<u8>>);

#[derive(Clone)]
pub struct Authorization {
    token: Arc<Zeroizing<String>>,
    origin: url::Origin,
}

impl Authorization {
    pub fn from_token(
        token: Zeroizing<String>,
        origin: &str,
    ) -> Result<Option<Self>, ArtifactHttpError> {
        if token.trim().is_empty() {
            return Ok(None);
        }
        Self::new(
            token,
            url::Url::parse(origin)
                .map_err(|error| ArtifactHttpError::InvalidUrl(error.to_string()))?,
        )
        .map(Some)
    }

    pub fn from_environment(
        variable: &str,
        origin: &str,
    ) -> Result<Option<Self>, ArtifactHttpError> {
        let Ok(token) = std::env::var(variable) else {
            return Ok(None);
        };
        Self::from_token(Zeroizing::new(token), origin)
    }

    fn new(token: Zeroizing<String>, origin: url::Url) -> Result<Self, ArtifactHttpError> {
        if origin.scheme() != "https" || origin.host_str().is_none() {
            return Err(ArtifactHttpError::HttpsOriginRequired);
        }
        Ok(Self {
            token: Arc::new(token),
            origin: origin.origin(),
        })
    }

    fn apply(
        &self,
        request: HttpClientRequest,
        url: &url::Url,
    ) -> Result<HttpClientRequest, ArtifactHttpError> {
        if url.origin() != self.origin {
            return Err(ArtifactHttpError::OriginChanged);
        }
        let encoded = Zeroizing::new(format!("Bearer {}", self.token.as_str()));
        let mut value = HeaderValue::from_str(&encoded)
            .map_err(|_| ArtifactHttpError::InvalidAuthorizationHeader)?;
        value.set_sensitive(true);
        Ok(request.header(HeaderName::from_static("authorization"), value))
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

impl TryFrom<&Get> for HttpClientConfig {
    type Error = String;

    fn try_from(input: &Get) -> Result<Self, Self::Error> {
        let url = url::Url::parse(&input.url).map_err(|error| error.to_string())?;
        let origin = input
            .authorization
            .as_ref()
            .map(|authorization| authorization.origin.clone());
        Ok(Self {
            user_agent: Some("vmux".into()),
            timeout: std::time::Duration::from_secs(60),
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

impl TryFrom<&Get> for HttpClientRequest {
    type Error = String;

    fn try_from(input: &Get) -> Result<Self, Self::Error> {
        let url = url::Url::parse(&input.url).map_err(|error| error.to_string())?;
        let request = Self::get(url.clone());
        match &input.authorization {
            Some(authorization) => authorization
                .apply(request, &url)
                .map_err(|error| error.to_string()),
            None => Ok(request),
        }
    }
}

fn submit_get(
    pending: Query<PendingJobData<Get>, PendingJobFilter<GetOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Get>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Long, move |cancel| {
            let result = (|| {
                if cancel.is_canceled() {
                    return Err("HTTP request canceled".into());
                }
                let client = HttpClient::new(HttpClientConfig::try_from(&job)?)
                    .map_err(|error| error.to_string())?;
                let mut response = client
                    .send(HttpClientRequest::try_from(&job)?)
                    .map_err(|error| error.to_string())?
                    .error_for_status()
                    .map_err(|error| error.to_string())?;
                let limit = job.limit.min(64 * 1024 * 1024);
                if response
                    .content_length()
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
        }) {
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

impl TryFrom<&LoopbackGet> for url::Url {
    type Error = String;

    fn try_from(input: &LoopbackGet) -> Result<Self, Self::Error> {
        let url = Self::parse(&input.url).map_err(|error| error.to_string())?;
        let loopback = matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && match url.host() {
                Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
                Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<LoopbackGet>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| {
                if cancel.is_canceled() {
                    return Err("HTTP request canceled".into());
                }
                let url = url::Url::try_from(&job)?;
                let client = HttpClient::new(HttpClientConfig {
                    user_agent: Some("vmux".into()),
                    redirect: RedirectPolicy::None,
                    timeout: std::time::Duration::from_secs(3),
                    ..Default::default()
                })
                .map_err(|error| error.to_string())?;
                let mut response = client
                    .send(HttpClientRequest::get(url))
                    .map_err(|error| error.to_string())?
                    .error_for_status()
                    .map_err(|error| error.to_string())?;
                let limit = job.limit.min(64 * 1024 * 1024);
                if response
                    .content_length()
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
        }) {
            commands
                .entity(entity)
                .try_remove::<LoopbackGet>()
                .try_insert(OperationState::Running);
        }
    }
}
