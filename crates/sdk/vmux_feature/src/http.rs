use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use async_io::Timer;
use bevy_app::App;
use bevy_ecs::prelude::*;
use reqwest::Url;
use uuid::Uuid;
use vmux_api::control::{ControlLease, ControlToken};
use vmux_ecs::Revision;
use vmux_job::{Job, JobPlugin};
use zeroize::Zeroizing;

mod polling;
mod receipt;
#[cfg(test)]
pub(crate) mod tests;

pub struct HttpPlugin;

impl bevy_app::Plugin for HttpPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::FeaturePlugin>() {
            app.add_plugins(crate::FeaturePlugin);
        }
        if !app.is_plugin_added::<crate::clock::ClockPlugin>() {
            app.add_plugins(crate::clock::ClockPlugin);
        }
        app.add_plugins((
            JobPlugin::<Fetch>::default(),
            polling::PollingPlugin,
            receipt::ReceiptPlugin,
        ));
    }
}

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
    ) -> Result<Self, String> {
        let token =
            ControlToken::new(token).map_err(|_| "invalid Control credential".to_string())?;
        Self::from_lease(ControlLease {
            token,
            account_id: account,
            device_id: device,
            workspace_id: workspace,
            environment,
            expires_at,
        })
    }

    pub fn from_lease(lease: ControlLease) -> Result<Self, String> {
        if !lease.valid() {
            return Err("invalid Control credential".into());
        }
        Ok(Self {
            lease: Arc::new(lease),
        })
    }
}

pub struct CredentialOps<'a>(pub &'a Credential);

impl CredentialOps<'_> {
    pub fn lease(&self) -> ControlLease {
        self.0.lease.as_ref().clone()
    }

    pub fn account(&self) -> Uuid {
        self.0.lease.account_id
    }
    pub fn device(&self) -> Uuid {
        self.0.lease.device_id
    }
    pub fn workspace(&self) -> Uuid {
        self.0.lease.workspace_id
    }
    pub fn environment(&self) -> &str {
        &self.0.lease.environment
    }
    pub fn expires_at(&self) -> u64 {
        self.0.lease.expires_at
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
#[component(immutable)]
pub struct CredentialSource(pub Entity);

#[derive(Component)]
pub struct RequireAuthorization;

impl Endpoint {
    pub fn new(url: &str) -> Result<Self, String> {
        let url = Url::parse(url).map_err(|error| error.to_string())?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if (url.scheme() != "https" && !(url.scheme() == "http" && local))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/v1/flags/snapshot"
        {
            return Err("feature endpoint must be HTTPS /v1/flags/snapshot without credentials, query or fragment".into());
        }
        Ok(Self(url))
    }
}

pub struct EndpointOps<'a>(pub &'a Endpoint);

impl EndpointOps<'_> {
    pub fn as_str(&self) -> &str {
        self.0.0.as_str()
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

struct PollStateOps<'a>(&'a PollState);

impl PollStateOps<'_> {
    fn delay(&self, entropy: u64) -> u64 {
        if self.0.failures == 0 {
            return 48 + entropy % 25;
        }
        let base = (5u64 << self.0.failures.saturating_sub(1).min(6)).min(250);
        let spread = base / 5;
        base - spread + entropy % (spread * 2 + 1)
    }
}

#[derive(Component)]
struct Pending {
    generation: u64,
    conditional: bool,
    credential: Option<(Entity, u64)>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    contexts: Vec<EvaluationContext>,
}

#[derive(Clone)]
struct EvaluationContext {
    scope: Entity,
    context: crate::flag::Context,
}

#[derive(Component)]
pub(crate) struct Authentication {
    pub(crate) source: Entity,
    pub(crate) source_revision: u64,
    pub(crate) generation: u64,
    pub(crate) revision: u64,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    contexts: Vec<EvaluationContext>,
}

pub(crate) struct AuthenticationOps<'a>(pub(crate) &'a Authentication);

impl AuthenticationOps<'_> {
    pub(crate) fn permits(&self, scope: Entity, context: &crate::flag::Context) -> bool {
        self.0
            .contexts
            .iter()
            .any(|captured| captured.scope == scope && captured.context == *context)
    }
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
    #[allow(unknown_lints, vmux_ecs_ownership)]
    contexts: Vec<EvaluationContext>,
}

#[derive(Component)]
struct Deadline {
    at: u64,
    timer: Timer,
}

#[derive(Clone, Component)]
#[component(immutable)]
struct Fetch {
    endpoint: Endpoint,
    environment: String,
    etag: Option<String>,
    credential: Option<Arc<Zeroizing<String>>>,
}

impl Job for Fetch {
    type Output = (u64, Result<Response, String>);

    fn run(self) -> Self::Output {
        (Entropy::sample(), self.get())
    }

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }
}

impl Fetch {
    fn get(mut self) -> Result<Response, String> {
        self.endpoint
            .0
            .query_pairs_mut()
            .append_pair("environment", &self.environment);
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|error| error.to_string())?;
        let mut request = client.get(self.endpoint.0);
        if let Some(credential) = self.credential {
            let mut header = reqwest::header::HeaderValue::from_str(credential.as_str())
                .map_err(|_| "invalid Control credential header")?;
            header.set_sensitive(true);
            request = request.header(reqwest::header::AUTHORIZATION, header);
        }
        if let Some(etag) = self.etag {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        let response = request.send().map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let mut etag = None;
        if let Some(header) = response.headers().get(reqwest::header::ETAG) {
            let header = header.to_str().map_err(|error| error.to_string())?;
            if header.len() > 128 {
                return Err("feature ETag exceeds 128 bytes".into());
            }
            etag = Some(header.to_string());
        }
        let mut bytes = Vec::new();
        response
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > 65536 {
            return Err("feature response exceeds 64 KiB".into());
        }
        Ok(Response {
            status,
            etag,
            bytes,
        })
    }
}

struct Response {
    status: u16,
    etag: Option<String>,
    bytes: Vec<u8>,
}

struct Entropy;

impl Entropy {
    fn sample() -> u64 {
        let mut bytes = [0u8; 8];
        if getrandom::fill(&mut bytes).is_err() {
            return 0;
        }
        u64::from_be_bytes(bytes)
    }
}

type Credentials<'w, 's> = Query<'w, 's, (&'static Credential, &'static Revision)>;
