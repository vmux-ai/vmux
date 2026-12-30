use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use bevy_app::{App, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use url::Url;
use uuid::Uuid;
use vmux_api::control::{ControlLease, ControlToken};
use vmux_ecs::{JobWake, Operation, OperationState, Revision};
use vmux_http::HeaderValue;
use vmux_http::client::{Client, ClientConfig, ClientRequest, RedirectPolicy};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, JobSet, Lane,
};
use zeroize::Zeroizing;

pub use admin_endpoint::{
    AdminEndpoint, AdminEndpointError, AdminEndpointSchema, AdminEndpointSpec,
    LoopbackAdminEndpoint,
};

mod admin_endpoint;
mod polling;
mod receipt;
#[cfg(test)]
pub(crate) mod tests;

pub struct HttpPlugin;

impl bevy_app::Plugin for HttpPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<FetchOutcome>::default(),
            polling::PollingPlugin,
            receipt::ReceiptPlugin,
        ))
        .add_systems(Update, submit_fetch.in_set(JobSet::Submit))
        .add_systems(PostUpdate, cleanup_fetch.in_set(JobSet::Cleanup));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<crate::RuntimePlugin>(),
            "HttpPlugin requires RuntimePlugin"
        );
        assert!(
            app.is_plugin_added::<crate::clock::ClockPlugin>(),
            "HttpPlugin requires ClockPlugin"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialError {
    Invalid,
}

impl fmt::Display for CredentialError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => formatter.write_str("invalid Control credential"),
        }
    }
}

impl Error for CredentialError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndpointError {
    InvalidUrl(String),
    UnsupportedEndpoint,
}

impl fmt::Display for EndpointError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(detail) => formatter.write_str(detail),
            Self::UnsupportedEndpoint => formatter.write_str(
                "feature endpoint must be HTTPS /v1/flags/snapshot without credentials, query or fragment",
            ),
        }
    }
}

impl Error for EndpointError {}

#[derive(Component, Clone, PartialEq, Eq)]
#[component(immutable)]
#[require(PollState)]
pub struct Endpoint(Url);

#[derive(Component)]
#[component(immutable)]
#[require(Revision)]
pub struct Credential {
    lease: Arc<ControlLease>,
}

impl Credential {
    pub fn new(
        token: String,
        account: Uuid,
        device: Uuid,
        workspace: Uuid,
        environment: String,
        expires_at: u64,
    ) -> Result<Self, CredentialError> {
        let token = ControlToken::try_from(token).map_err(|_| CredentialError::Invalid)?;
        Self::from_lease(ControlLease {
            token,
            account_id: account,
            device_id: device,
            workspace_id: workspace,
            environment,
            expires_at,
        })
    }

    pub fn from_lease(lease: ControlLease) -> Result<Self, CredentialError> {
        if !bool::from(&lease) {
            return Err(CredentialError::Invalid);
        }
        Ok(Self {
            lease: Arc::new(lease),
        })
    }
}

impl AsRef<ControlLease> for Credential {
    fn as_ref(&self) -> &ControlLease {
        &self.lease
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
#[component(immutable)]
pub struct CredentialSource(pub Entity);

#[derive(Component)]
pub struct RequireAuthorization;

impl Endpoint {
    pub fn new(url: &str) -> Result<Self, EndpointError> {
        let url = Url::parse(url).map_err(|error| EndpointError::InvalidUrl(error.to_string()))?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if (url.scheme() != "https" && !(url.scheme() == "http" && local))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/v1/flags/snapshot"
        {
            return Err(EndpointError::UnsupportedEndpoint);
        }
        Ok(Self(url))
    }
}

impl AsRef<str> for Endpoint {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Component, Default)]
struct PollState {
    next_at: u64,
    pending: Option<Entity>,
    generation: u64,
    failures: u8,
    etag: Option<String>,
    credential: Option<(Entity, u64)>,
    requires_authorization: bool,
}

#[derive(Clone, Copy)]
struct PollDelay(u64);

impl From<(&PollState, u64)> for PollDelay {
    fn from((state, entropy): (&PollState, u64)) -> Self {
        if state.failures == 0 {
            return Self(48 + entropy % 25);
        }
        let base = (5u64 << state.failures.saturating_sub(1).min(6)).min(250);
        let spread = base / 5;
        Self(base - spread + entropy % (spread * 2 + 1))
    }
}

#[derive(Component)]
struct Pending {
    generation: u64,
    conditional: bool,
    credential: Option<(Entity, u64)>,
    contexts: Vec<(Entity, crate::flag::Context)>,
}

#[derive(Component)]
pub(crate) struct Authentication {
    pub(crate) source: Entity,
    pub(crate) source_revision: u64,
    pub(crate) generation: u64,
    pub(crate) revision: u64,
    pub(crate) contexts: Vec<(Entity, crate::flag::Context)>,
}

#[derive(Component)]
struct Candidate {
    receipt: Entity,
    environment: String,
    generation: u64,
    revision: u64,
    issued_at: u64,
    valid_until: u64,
    fingerprint: [u8; 32],
    etag: Option<String>,
    entropy: u64,
    credential: Option<(Entity, u64)>,
    contexts: Vec<(Entity, crate::flag::Context)>,
}

struct PollWake;

#[derive(Component)]
struct PollDeadline(u64);

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

#[derive(Component)]
#[component(immutable)]
struct SubmittedOwner(Option<Entity>);

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
struct Fetch {
    url: Url,
    environment: String,
    etag: Option<String>,
    credential: Option<Arc<Zeroizing<String>>>,
}

#[derive(Component)]
struct FetchOutcome {
    entropy: u64,
    result: Option<Result<Response, String>>,
}

fn cleanup_fetch(
    requests: Query<(Entity, &OperationState), (With<Operation>, With<Fetch>)>,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Fetch>();
        }
    }
}

fn submit_fetch(
    pending: Query<
        (
            Entity,
            &Fetch,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<FetchOutcome>>,
            Without<FetchOutcome>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Fetch>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let mut entropy_bytes = [0u8; 8];
                let entropy = if getrandom::fill(&mut entropy_bytes).is_ok() {
                    u64::from_be_bytes(entropy_bytes)
                } else {
                    0
                };
                let result = (|| {
                    let mut url = job.url;
                    url.query_pairs_mut()
                        .append_pair("environment", &job.environment);
                    let client = Client::new(ClientConfig {
                        redirect: RedirectPolicy::None,
                        connect_timeout: Duration::from_secs(3),
                        timeout: Duration::from_secs(5),
                        ..Default::default()
                    })
                    .map_err(|error| error.to_string())?;
                    let mut request = ClientRequest::get(url);
                    if let Some(credential) = job.credential {
                        let mut header = HeaderValue::from_str(credential.as_str())
                            .map_err(|_| "invalid Control credential header")?;
                        header.set_sensitive(true);
                        request = request
                            .header(vmux_http::HeaderName::from_static("authorization"), header);
                    }
                    if let Some(etag) = job.etag {
                        let header =
                            HeaderValue::from_str(&etag).map_err(|_| "invalid ETag header")?;
                        request = request
                            .header(vmux_http::HeaderName::from_static("if-none-match"), header);
                    }
                    let response = client.send(request).map_err(|error| error.to_string())?;
                    let status = response.status().as_u16();
                    let mut etag = None;
                    if let Some(header) = response.headers().get("etag") {
                        let header = header.to_str().map_err(|error| error.to_string())?;
                        if header.len() > 128 {
                            return Err("feature ETag exceeds 128 bytes".into());
                        }
                        etag = Some(header.to_string());
                    }
                    let bytes = response
                        .read_bounded(65536, "feature response")
                        .map_err(|error| error.to_string())?;
                    Ok(Response {
                        status,
                        etag,
                        bytes,
                    })
                })();
                FetchOutcome {
                    entropy,
                    result: Some(result),
                }
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Fetch>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

struct Response {
    status: u16,
    etag: Option<String>,
    bytes: Vec<u8>,
}
