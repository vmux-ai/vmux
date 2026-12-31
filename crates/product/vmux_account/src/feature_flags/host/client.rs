use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use sha2::{Digest, Sha256};
use url::Url;
use vmux_ecs::{JobWake, Operation, OperationState, Revision};
pub(crate) use vmux_flag::http::AdminEndpoint as Endpoint;
use vmux_flag::http::{Credential, CredentialSource};
use vmux_flag::snapshot::Document;
use vmux_http::client::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse, RedirectPolicy,
};
use vmux_http::{HeaderName, HeaderValue, Method};
use vmux_job::{JobSet, WorkerTaskPlugin};

use super::super::administration::{self, Snapshot};

mod read;
mod write;

pub(super) struct ClientPlugin;

impl Plugin for ClientPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<InspectOutcome>::default(),
            WorkerTaskPlugin::<SnapshotOutcome>::default(),
            WorkerTaskPlugin::<AuditOutcome>::default(),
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

#[derive(Component)]
#[component(immutable)]
pub(super) struct SubmittedOwner(pub(super) Option<Entity>);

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

impl
    TryFrom<(
        &Endpoint,
        Option<&CredentialSource>,
        Option<(&Credential, &Revision)>,
        u64,
    )> for EndpointSummary
{
    type Error = String;

    fn try_from(
        (endpoint, source, credential, now): (
            &Endpoint,
            Option<&CredentialSource>,
            Option<(&Credential, &Revision)>,
            u64,
        ),
    ) -> Result<Self, Self::Error> {
        match (source, endpoint.source) {
            (None, None) => Ok(Self::from(endpoint)),
            (Some(source), Some((expected, revision))) if source.0 == expected => {
                let (credential, current) =
                    credential.ok_or_else(|| "features-authorization-unavailable".to_string())?;
                if current.0 != revision
                    || credential.as_ref().environment != endpoint.environment
                    || credential.as_ref().expires_at <= now
                {
                    return Err("features-authorization-unavailable".into());
                }
                Ok(Self::from(endpoint))
            }
            _ => Err("features-authorization-unavailable".into()),
        }
    }
}

#[derive(Clone)]
pub(super) struct AdminHttpClient {
    pub(super) url: Url,
    pub(super) environment: String,
    pub(super) bearer: Option<String>,
    pub(super) schema: u32,
}

impl From<&Endpoint> for AdminHttpClient {
    fn from(endpoint: &Endpoint) -> Self {
        let bearer = endpoint
            .captured
            .as_ref()
            .map(|token| token.as_ref().to_owned())
            .or_else(|| endpoint.credential.clone());
        Self {
            url: endpoint.url.clone(),
            environment: endpoint.environment.clone(),
            bearer,
            schema: endpoint.schema,
        }
    }
}

impl
    TryFrom<(
        &Endpoint,
        Option<&CredentialSource>,
        Option<(&Credential, &Revision)>,
        u64,
    )> for AdminHttpClient
{
    type Error = String;

    fn try_from(
        (endpoint, source, credential, now): (
            &Endpoint,
            Option<&CredentialSource>,
            Option<(&Credential, &Revision)>,
            u64,
        ),
    ) -> Result<Self, Self::Error> {
        let captured = match (source, endpoint.source) {
            (None, None) => None,
            (Some(source), Some((expected, revision))) if source.0 == expected => {
                let (credential, current) =
                    credential.ok_or_else(|| "features-authorization-unavailable".to_string())?;
                if current.0 != revision
                    || credential.as_ref().environment != endpoint.environment
                    || credential.as_ref().expires_at <= now
                {
                    return Err("features-authorization-unavailable".into());
                }
                Some(credential.as_ref().token.as_ref().to_owned())
            }
            _ => return Err("features-authorization-unavailable".into()),
        };
        Ok(Self {
            url: endpoint.url.clone(),
            environment: endpoint.environment.clone(),
            bearer: captured.or_else(|| endpoint.credential.clone()),
            schema: endpoint.schema,
        })
    }
}

impl
    From<(
        &AdminHttpClient,
        Method,
        Result<Url, String>,
        Option<Vec<u8>>,
    )> for SnapshotOutcome
{
    fn from(
        (client, method, url, body): (
            &AdminHttpClient,
            Method,
            Result<Url, String>,
            Option<Vec<u8>>,
        ),
    ) -> Self {
        let result = (|| {
            let url = url?;
            let http = Client::try_from(ClientConfig {
                redirect: RedirectPolicy::None,
                connect_timeout: Duration::from_secs(3),
                timeout: Duration::from_secs(8),
                ..Default::default()
            })
            .map_err(|error| error.to_string())?;
            let mut request = ClientRequest::from((method, url));
            if let Some(credential) = &client.bearer {
                request = ClientRequest::try_from((request, credential.as_str()))
                    .map_err(|error| error.to_string())?;
            }
            if let Some(body) = body {
                request = ClientRequest::from((
                    request,
                    HeaderName::from_static("content-type"),
                    HeaderValue::from_static("application/json"),
                ));
                request = ClientRequest::from((request, body));
            }
            let response =
                ClientResponse::try_from((&http, request)).map_err(|error| error.to_string())?;
            let status = response.status;
            let bytes = Vec::<u8>::try_from(BoundedResponse(
                response,
                2 * 1024 * 1024,
                "Feature response",
            ))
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
            Snapshot::try_from((bytes.as_slice(), client.environment.as_str()))
        })();
        Self(Some(result))
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Inspect(pub(super) AdminHttpClient);

#[derive(Component)]
pub(super) struct InspectOutcome(pub(super) Option<Result<Document, String>>);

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
