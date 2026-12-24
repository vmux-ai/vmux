use std::fmt;
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use sha2::{Digest, Sha256};
use url::Url;
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest, RedirectPolicy};
use vmux_http::{HeaderName, HeaderValue, Method};
use vmux_job::{BlockingTaskPlugin, BlockingTaskRunning, JobSet};

use crate::administration::{self, Snapshot};

mod read;
mod write;

pub(super) struct ClientPlugin;

impl Plugin for ClientPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<InspectOutcome>::default(),
            BlockingTaskPlugin::<SnapshotOutcome>::default(),
            BlockingTaskPlugin::<AuditOutcome>::default(),
            read::ReadClientPlugin,
            write::WriteClientPlugin,
        ))
        .add_systems(
            PostUpdate,
            (
                cleanup_request::<Inspect>,
                cleanup_request::<Load>,
                cleanup_request::<Save>,
                cleanup_request::<Review>,
                cleanup_request::<Publish>,
                cleanup_request::<Discard>,
                cleanup_request::<Audit>,
                cleanup_request::<Rollback>,
            )
                .in_set(JobSet::Cleanup),
        );
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

type TerminalClient<'w, 's, In> =
    Query<'w, 's, (Entity, &'static OperationState), (With<Operation>, With<In>)>;

fn cleanup_request<In: Component>(requests: TerminalClient<In>, mut commands: Commands) {
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<In>();
        }
    }
}

type PendingClient<'w, 's, In, Out> = Query<
    'w,
    's,
    (
        Entity,
        &'static In,
        Option<&'static ChildOf>,
        &'static OperationState,
        Option<&'static SubmittedOwner>,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<Out>>,
        Without<Out>,
    ),
>;

type PendingClientWithPayload<'w, 's, In, Payload, Out> = Query<
    'w,
    's,
    (
        Entity,
        &'static In,
        &'static Payload,
        Option<&'static ChildOf>,
        &'static OperationState,
        Option<&'static SubmittedOwner>,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<Out>>,
        Without<Out>,
    ),
>;

#[derive(Component)]
#[component(immutable)]
pub(super) struct SubmittedOwner(pub(super) Option<Entity>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdminEndpointError {
    InvalidUrl(String),
    InvalidEndpoint,
    UnsupportedSchema(u32),
    NotLoopback,
}

impl fmt::Display for AdminEndpointError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(detail) => formatter.write_str(detail),
            Self::InvalidEndpoint => formatter.write_str("Invalid feature administration endpoint"),
            Self::UnsupportedSchema(_) => formatter.write_str("unsupported administration schema"),
            Self::NotLoopback => {
                formatter.write_str("feature administration endpoint must be loopback")
            }
        }
    }
}

impl std::error::Error for AdminEndpointError {}

#[derive(Component, Clone)]
#[component(immutable)]
pub struct Endpoint {
    url: Url,
    pub(crate) environment: String,
    credential: Option<String>,
    pub(crate) source: Option<(Entity, u64)>,
    captured: Option<vmux_api::control::ControlToken>,
    schema: u32,
}

impl Endpoint {
    pub fn new(
        url: &str,
        environment: &str,
        credential: Option<String>,
    ) -> Result<Self, AdminEndpointError> {
        let url =
            Url::parse(url).map_err(|error| AdminEndpointError::InvalidUrl(error.to_string()))?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if (url.scheme() != "https" && !(local && url.scheme() == "http"))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
            || environment.is_empty()
            || environment.len() > 64
            || !environment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || credential.as_ref().is_some_and(|token| {
                token.is_empty()
                    || token.len() > 256
                    || !token.bytes().all(|byte| byte.is_ascii_graphic())
            })
        {
            return Err(AdminEndpointError::InvalidEndpoint);
        }
        Ok(Self {
            schema: if local { 1 } else { 2 },
            source: None,
            captured: None,
            url,
            environment: environment.into(),
            credential,
        })
    }

    pub fn schema(mut self, schema: u32) -> Result<Self, AdminEndpointError> {
        if !matches!(schema, 1 | 2) {
            return Err(AdminEndpointError::UnsupportedSchema(schema));
        }
        self.schema = schema;
        Ok(self)
    }

    pub fn loopback(self) -> Result<Self, AdminEndpointError> {
        if matches!(
            self.url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        ) {
            Ok(self)
        } else {
            Err(AdminEndpointError::NotLoopback)
        }
    }

    pub(crate) fn with_captured(mut self, credential: Option<&crate::http::Credential>) -> Self {
        self.captured = credential.map(|credential| credential.as_ref().token.clone());
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EndpointSummary {
    pub(crate) typed: bool,
    pub(crate) writable: bool,
    pub(crate) fingerprint: [u8; 32],
}

impl From<&Endpoint> for EndpointSummary {
    fn from(endpoint: &Endpoint) -> Self {
        let mut digest = Sha256::new();
        digest.update(endpoint.schema.to_be_bytes());
        if let Some((source, revision)) = endpoint.source {
            digest.update(source.to_bits().to_be_bytes());
            digest.update(revision.to_be_bytes());
        }
        for value in [
            endpoint.url.as_str(),
            endpoint.environment.as_str(),
            endpoint.credential.as_deref().unwrap_or(""),
        ] {
            digest.update((value.len() as u64).to_be_bytes());
            digest.update(value.as_bytes());
        }
        Self {
            typed: endpoint.schema == 2,
            writable: endpoint.credential.is_some() || endpoint.source.is_some(),
            fingerprint: digest.finalize().into(),
        }
    }
}

#[derive(Clone)]
pub(super) struct AdminHttpClient {
    url: Url,
    pub(super) environment: String,
    bearer: Option<String>,
    pub(super) schema: u32,
}

impl From<&Endpoint> for AdminHttpClient {
    fn from(endpoint: &Endpoint) -> Self {
        let bearer = endpoint
            .captured
            .as_ref()
            .map(|token| token.as_str().to_owned())
            .or_else(|| endpoint.credential.clone());
        Self {
            url: endpoint.url.clone(),
            environment: endpoint.environment.clone(),
            bearer,
            schema: endpoint.schema,
        }
    }
}

impl AdminHttpClient {
    fn draft_url(&self, legacy: &str, draft_id: &str) -> Result<Url, String> {
        if !Snapshot::valid_identifier(draft_id) {
            return Err("invalid draft identifier".into());
        }
        let mut url = self.url.clone();
        if self.schema == 1 {
            return url.join(legacy).map_err(|error| error.to_string());
        }
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|()| "invalid administration endpoint url".to_string())?;
            segments.clear();
            segments.push("v1");
            segments.push("flag-environments");
            segments.push(&self.environment);
            segments.push("drafts");
            segments.push(draft_id);
        }
        Ok(url)
    }

    fn path(&self, legacy: &str, operation: &str) -> String {
        if self.schema == 1 {
            return legacy.into();
        }
        format!("/v1/flag-environments/{}{}", self.environment, operation)
    }

    fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let url = self.url.join(path).map_err(|error| error.to_string())?;
        self.request_url(method, url, body)
    }

    fn request_url(
        &self,
        method: Method,
        url: Url,
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let client = HttpClient::new(HttpClientConfig {
            redirect: RedirectPolicy::None,
            connect_timeout: Duration::from_secs(3),
            timeout: Duration::from_secs(8),
            ..Default::default()
        })
        .map_err(|error| error.to_string())?;
        let mut request = HttpClientRequest::new(method, url);
        if let Some(credential) = &self.bearer {
            request = request
                .bearer_auth(credential)
                .map_err(|error| error.to_string())?;
        }
        if let Some(body) = body {
            request = request
                .header(
                    HeaderName::from_static("content-type"),
                    HeaderValue::from_static("application/json"),
                )
                .body(body);
        }
        let response = client.send(request).map_err(|error| error.to_string())?;
        let status = response.status();
        let bytes = response
            .read_bounded(2 * 1024 * 1024, "Feature response")
            .map_err(|error| error.to_string())?;
        if !status.is_success() {
            let detail = match serde_json::from_slice::<administration::Refusal>(&bytes) {
                Ok(refusal) => refusal.message,
                Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
            };
            return Err(format!(
                "HTTP {status}: {}",
                detail.chars().take(512).collect::<String>()
            ));
        }
        Ok(bytes)
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Inspect(pub(super) AdminHttpClient);

#[derive(Component)]
pub(super) struct InspectOutcome(pub(super) Option<Result<crate::snapshot::Document, String>>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Load(pub(super) AdminHttpClient);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Save(pub(super) AdminHttpClient);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Review(pub(super) AdminHttpClient);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Publish(pub(super) AdminHttpClient);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Discard(pub(super) AdminHttpClient);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Rollback(pub(super) AdminHttpClient);

#[derive(Component)]
pub(super) struct SnapshotOutcome(pub(super) Option<Result<Snapshot, String>>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Audit(pub(super) AdminHttpClient);

#[derive(Component)]
pub(super) struct AuditOutcome(pub(super) Option<Result<administration::AuditPage, String>>);
