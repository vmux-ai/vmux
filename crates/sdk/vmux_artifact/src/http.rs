use std::fmt;
use std::io::Read;
use std::sync::Arc;

use bevy_app::{App, Plugin};
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest, RedirectPolicy};
use vmux_http::{HeaderName, HeaderValue};
use vmux_job::{CancelToken, Job, JobPlugin};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

pub struct ArtifactHttpPlugin;

impl Plugin for ArtifactHttpPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<Get>::default(),
            JobPlugin::<LoopbackGet>::default(),
        ));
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
    pub fn from_environment(
        variable: &str,
        origin: &str,
    ) -> Result<Option<Self>, ArtifactHttpError> {
        let token = match std::env::var(variable) {
            Ok(token) => Zeroizing::new(token),
            _ => return Ok(None),
        };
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

#[derive(Clone)]
pub struct Get {
    pub url: String,
    pub limit: usize,
    pub authorization: Option<Authorization>,
}

impl Get {
    fn client_config(&self) -> Result<HttpClientConfig, String> {
        let url = url::Url::parse(&self.url).map_err(|error| error.to_string())?;
        let origin = self
            .authorization
            .as_ref()
            .map(|authorization| authorization.origin.clone());
        Ok(HttpClientConfig {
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

    fn request(&self) -> Result<HttpClientRequest, String> {
        let url = url::Url::parse(&self.url).map_err(|error| error.to_string())?;
        let request = HttpClientRequest::get(url.clone());
        match &self.authorization {
            Some(authorization) => authorization
                .apply(request, &url)
                .map_err(|error| error.to_string()),
            None => Ok(request),
        }
    }
}

impl Job for Get {
    type Output = Result<HttpBytes, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("HTTP request canceled".into());
        }
        let client = HttpClient::new(self.client_config()?).map_err(|error| error.to_string())?;
        let mut response = client
            .send(self.request()?)
            .map_err(|error| error.to_string())?
            .error_for_status()
            .map_err(|error| error.to_string())?;
        let limit = self.limit.min(64 * 1024 * 1024);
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
    }
}

#[derive(Clone)]
pub struct LoopbackGet {
    pub url: String,
    pub limit: usize,
}

impl LoopbackGet {
    fn validate_url(&self) -> Result<url::Url, String> {
        let url = url::Url::parse(&self.url).map_err(|error| error.to_string())?;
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

impl Job for LoopbackGet {
    type Output = Result<HttpBytes, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Short
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("HTTP request canceled".into());
        }
        let url = self.validate_url()?;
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
        let limit = self.limit.min(64 * 1024 * 1024);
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
    }
}
