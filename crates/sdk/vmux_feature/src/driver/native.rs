use std::io::Read as _;
use std::time::Duration;

use bevy_ecs::prelude::*;
use reqwest::Url;
use sha2::{Digest, Sha256};
use vmux_job::Job;

use crate::administration::{self, Snapshot};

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
    pub fn new(url: &str, environment: &str, credential: Option<String>) -> Result<Self, String> {
        let url = Url::parse(url).map_err(|error| error.to_string())?;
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
            return Err("Invalid feature administration endpoint".into());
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

    pub fn schema(mut self, schema: u32) -> Result<Self, String> {
        if !matches!(schema, 1 | 2) {
            return Err("unsupported administration schema".into());
        }
        self.schema = schema;
        Ok(self)
    }
}

pub struct EndpointOps<'a>(pub &'a Endpoint);

impl EndpointOps<'_> {
    pub(crate) fn typed(&self) -> bool {
        self.0.schema == 2
    }

    pub(crate) fn writable(&self) -> bool {
        self.0.credential.is_some() || self.0.source.is_some()
    }

    pub(crate) fn capture(&self, credential: Option<&crate::http::Credential>) -> Endpoint {
        let mut endpoint = self.0.clone();
        endpoint.captured =
            credential.map(|credential| crate::http::CredentialOps(credential).lease().token);
        endpoint
    }

    fn draft_url(&self, legacy: &str, draft_id: &str) -> Result<Url, String> {
        if !Snapshot::valid_identifier(draft_id) {
            return Err("invalid draft identifier".into());
        }
        let mut url = self.0.url.clone();
        if self.0.schema == 1 {
            return url.join(legacy).map_err(|error| error.to_string());
        }
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|()| "invalid administration endpoint url".to_string())?;
            segments.clear();
            segments.push("v1");
            segments.push("flag-environments");
            segments.push(&self.0.environment);
            segments.push("drafts");
            segments.push(draft_id);
        }
        Ok(url)
    }

    fn path(&self, legacy: &str, operation: &str) -> String {
        if self.0.schema == 1 {
            return legacy.into();
        }
        format!("/v1/flag-environments/{}{}", self.0.environment, operation)
    }

    pub fn is_loopback(&self) -> bool {
        matches!(
            self.0.url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]")
        )
    }

    pub(crate) fn fingerprint(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(self.0.schema.to_be_bytes());
        if let Some((source, revision)) = self.0.source {
            digest.update(source.to_bits().to_be_bytes());
            digest.update(revision.to_be_bytes());
        }
        for value in [
            self.0.url.as_str(),
            self.0.environment.as_str(),
            self.0.credential.as_deref().unwrap_or(""),
        ] {
            digest.update((value.len() as u64).to_be_bytes());
            digest.update(value.as_bytes());
        }
        digest.finalize().into()
    }
}

struct NativeHttpClient;

impl NativeHttpClient {
    fn request(
        endpoint: &Endpoint,
        method: reqwest::Method,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let url = endpoint.url.join(path).map_err(|error| error.to_string())?;
        Self::request_url(endpoint, method, url, body)
    }

    fn request_url(
        endpoint: &Endpoint,
        method: reqwest::Method,
        url: Url,
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|error| error.to_string())?;
        let mut request = client.request(method, url);
        if let Some(credential) = &endpoint.captured {
            request = request.bearer_auth(credential.as_str());
        } else if let Some(credential) = &endpoint.credential {
            request = request.bearer_auth(credential);
        }
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(body);
        }
        let response = request.send().map_err(|error| error.to_string())?;
        let status = response.status();
        let mut bytes = Vec::new();
        response
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > 2 * 1024 * 1024 {
            return Err("Feature response exceeds 2 MiB".into());
        }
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

#[derive(Clone)]
pub(crate) struct Inspect {
    pub endpoint: Endpoint,
}

impl Job for Inspect {
    type Output = Result<crate::snapshot::Document, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        let path = format!(
            "/v1/flags/snapshot?environment={}",
            self.endpoint.environment
        );
        let bytes = NativeHttpClient::request(&self.endpoint, reqwest::Method::GET, &path, None)?;
        crate::snapshot::Document::decode(&bytes)
    }
}

#[derive(Clone)]
pub(crate) struct Load {
    pub endpoint: Endpoint,
}

impl Job for Load {
    type Output = Result<Snapshot, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        let bytes = NativeHttpClient::request(
            &self.endpoint,
            reqwest::Method::GET,
            &EndpointOps(&self.endpoint).path("/v1/flags/administration", ""),
            None,
        )?;
        Snapshot::decode(&bytes, &self.endpoint.environment)
    }
}

#[derive(Clone)]
pub(crate) struct Save {
    pub endpoint: Endpoint,
    pub request: administration::Save,
}

impl Job for Save {
    type Output = Result<Snapshot, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        let body = if self.endpoint.schema == 1 {
            let mut changes = std::collections::BTreeMap::new();
            for (key, configuration) in &self.request.changes {
                changes.insert(
                    key.clone(),
                    crate::flag::ConfigurationOps(configuration)
                        .legacy_boolean()
                        .ok_or("features-typed-unavailable")?,
                );
            }
            serde_json::to_vec(&administration::Save {
                operation_id: String::new(),
                draft_id: self.request.draft_id.clone(),
                expected_revision: self.request.expected_revision,
                base_revision: self.request.base_revision,
                changes,
            })
        } else {
            serde_json::to_vec(&self.request)
        }
        .map_err(|error| error.to_string())?;
        let url =
            EndpointOps(&self.endpoint).draft_url("/v1/flags/draft", &self.request.draft_id)?;
        let bytes = NativeHttpClient::request_url(
            &self.endpoint,
            if self.endpoint.schema == 1 {
                reqwest::Method::POST
            } else {
                reqwest::Method::PUT
            },
            url,
            Some(body),
        )?;
        Snapshot::decode(&bytes, &self.endpoint.environment)
    }
}

#[derive(Clone)]
pub(crate) struct Review {
    pub endpoint: Endpoint,
    pub request: administration::Review,
}

impl Job for Review {
    type Output = Result<Snapshot, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        let mut request = self.request;
        if self.endpoint.schema == 1 {
            request.operation_id.clear();
        }
        let body = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
        let bytes = NativeHttpClient::request(
            &self.endpoint,
            reqwest::Method::POST,
            &EndpointOps(&self.endpoint).path("/v1/flags/review", "/review"),
            Some(body),
        )?;
        Snapshot::decode(&bytes, &self.endpoint.environment)
    }
}

#[derive(Clone)]
pub(crate) struct Publish {
    pub endpoint: Endpoint,
    pub request: administration::Publish,
}

impl Job for Publish {
    type Output = Result<Snapshot, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        let body = serde_json::to_vec(&self.request).map_err(|error| error.to_string())?;
        let bytes = NativeHttpClient::request(
            &self.endpoint,
            reqwest::Method::POST,
            &EndpointOps(&self.endpoint).path("/v1/flags/publish", "/publish"),
            Some(body),
        )?;
        Snapshot::decode(&bytes, &self.endpoint.environment)
    }
}

#[derive(Clone)]
pub(crate) struct Discard {
    pub endpoint: Endpoint,
    pub request: administration::Discard,
}

impl Job for Discard {
    type Output = Result<Snapshot, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        let mut request = self.request;
        if self.endpoint.schema == 1 {
            request.operation_id.clear();
        }
        let url = EndpointOps(&self.endpoint).draft_url("/v1/flags/discard", &request.draft_id)?;
        let body = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
        let bytes = NativeHttpClient::request_url(
            &self.endpoint,
            if self.endpoint.schema == 1 {
                reqwest::Method::POST
            } else {
                reqwest::Method::DELETE
            },
            url,
            Some(body),
        )?;
        Snapshot::decode(&bytes, &self.endpoint.environment)
    }
}

#[derive(Clone)]
pub(crate) struct Audit {
    pub endpoint: Endpoint,
    pub request: administration::ListAudit,
}

impl Job for Audit {
    type Output = Result<administration::AuditPage, String>;
    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }
    fn run(self) -> Self::Output {
        let mut path = EndpointOps(&self.endpoint).path("/v1/flags/audit", "/audit");
        path.push_str(&format!("?limit={}", self.request.limit));
        if let Some(before) = self.request.before {
            path.push_str(&format!("&before={before}"));
        }
        let bytes = NativeHttpClient::request(&self.endpoint, reqwest::Method::GET, &path, None)?;
        administration::AuditPage::decode(&bytes, &self.endpoint.environment, &self.request)
    }
}

#[derive(Clone)]
pub(crate) struct Rollback {
    pub endpoint: Endpoint,
    pub request: administration::Rollback,
}

impl Job for Rollback {
    type Output = Result<Snapshot, String>;
    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }
    fn run(self) -> Self::Output {
        let body = serde_json::to_vec(&self.request).map_err(|error| error.to_string())?;
        let bytes = NativeHttpClient::request(
            &self.endpoint,
            reqwest::Method::POST,
            &EndpointOps(&self.endpoint).path("/v1/flags/rollback", "/rollback"),
            Some(body),
        )?;
        Snapshot::decode(&bytes, &self.endpoint.environment)
    }
}
