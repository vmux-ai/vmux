use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "client-async")]
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
#[cfg(feature = "client-async")]
use http_body_util::BodyExt;
use serde::Serialize;
pub use url::Url;

pub use error::HttpClientError;
#[cfg(feature = "client-async")]
use stream::AsyncGet;
use wire::{ClientWire, HttpBodyReader, TlsStore};

mod codec;
mod error;
mod stream;
#[cfg(test)]
mod tests;
mod wire;

type RedirectGuard = Arc<dyn Fn(&[Url], &Url) -> Result<bool, String> + Send + Sync>;

#[derive(Clone)]
pub enum RedirectPolicy {
    None,
    Limit(usize),
    Custom(RedirectGuard),
}

impl Default for RedirectPolicy {
    fn default() -> Self {
        Self::Limit(5)
    }
}

#[derive(Clone)]
pub struct HttpClientConfig {
    pub connect_timeout: Duration,
    pub timeout: Duration,
    pub user_agent: Option<String>,
    pub redirect: RedirectPolicy,
    pub https_only: bool,
    pub extra_root_certs_der: Vec<Vec<u8>>,
}

impl Default for HttpClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(30),
            user_agent: None,
            redirect: RedirectPolicy::default(),
            https_only: false,
            extra_root_certs_der: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct HttpClient {
    config: HttpClientConfig,
    tls: Arc<rustls::ClientConfig>,
}

impl HttpClient {
    pub fn new(config: HttpClientConfig) -> Result<Self, HttpClientError> {
        let tls = TlsStore(&config.extra_root_certs_der).build()?;
        Ok(Self { config, tls })
    }

    pub fn send(&self, request: HttpClientRequest) -> Result<HttpClientResponse, HttpClientError> {
        let mut current_method = request.method;
        let mut current_url = request.url;
        let mut current_headers = request.headers;
        let mut current_body = request.body;
        let mut history: Vec<Url> = Vec::new();
        loop {
            if self.config.https_only && current_url.scheme() != "https" {
                return Err(HttpClientError::HttpsRequired);
            }
            let response = ClientWire(&self.config).execute(
                &self.tls,
                &current_method,
                &current_url,
                &current_headers,
                &current_body,
            )?;
            let is_redirect = matches!(
                response.status,
                StatusCode::MOVED_PERMANENTLY
                    | StatusCode::FOUND
                    | StatusCode::SEE_OTHER
                    | StatusCode::TEMPORARY_REDIRECT
                    | StatusCode::PERMANENT_REDIRECT
            );
            if !is_redirect {
                return Ok(response);
            }
            let Some(location) = response
                .headers
                .get(http::header::LOCATION)
                .and_then(|value| value.to_str().ok())
            else {
                return Ok(response);
            };
            let next_url = current_url
                .join(location)
                .map_err(|error| HttpClientError::InvalidRedirectLocation(error.to_string()))?;
            history.push(current_url.clone());
            let follow = match &self.config.redirect {
                RedirectPolicy::None => false,
                RedirectPolicy::Limit(max) => {
                    if history.len() > *max {
                        return Err(HttpClientError::TooManyRedirects { limit: *max });
                    }
                    true
                }
                RedirectPolicy::Custom(guard) => {
                    guard(&history, &next_url).map_err(HttpClientError::RedirectRejected)?
                }
            };
            if !follow {
                return Ok(response);
            }
            let same_origin = current_url.scheme() == next_url.scheme()
                && current_url.host_str() == next_url.host_str()
                && current_url.port_or_known_default() == next_url.port_or_known_default();
            if !same_origin {
                current_headers.remove(http::header::AUTHORIZATION);
                current_headers.remove(http::header::COOKIE);
            }
            if response.status == StatusCode::SEE_OTHER
                || ((response.status == StatusCode::MOVED_PERMANENTLY
                    || response.status == StatusCode::FOUND)
                    && current_method == Method::POST)
            {
                current_method = Method::GET;
                current_body.clear();
                current_headers.remove(http::header::CONTENT_TYPE);
                current_headers.remove(http::header::CONTENT_LENGTH);
            }
            current_url = next_url;
        }
    }
}

#[derive(Clone, Debug)]
pub struct HttpClientRequest {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl HttpClientRequest {
    pub fn new(method: Method, url: Url) -> Self {
        Self {
            method,
            url,
            headers: HeaderMap::new(),
            body: Vec::new(),
        }
    }

    pub fn get(url: Url) -> Self {
        Self::new(Method::GET, url)
    }

    pub fn post(url: Url) -> Self {
        Self::new(Method::POST, url)
    }

    pub fn header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.insert(name, value);
        self
    }

    pub fn header_str(self, name: &str, value: &str) -> Result<Self, HttpClientError> {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| HttpClientError::InvalidHeaderName(name.to_string()))?;
        let header_value =
            HeaderValue::from_str(value).map_err(|_| HttpClientError::InvalidHeaderValue {
                name: name.to_string(),
            })?;
        Ok(self.header(header_name, header_value))
    }

    pub fn bearer_auth(self, token: &str) -> Result<Self, HttpClientError> {
        let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| HttpClientError::InvalidBearerAuth)?;
        value.set_sensitive(true);
        Ok(self.header(http::header::AUTHORIZATION, value))
    }

    pub fn body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    pub fn json<T: Serialize + ?Sized>(self, value: &T) -> Result<Self, HttpClientError> {
        let body = serde_json::to_vec(value)
            .map_err(|error| HttpClientError::JsonSerialize(error.to_string()))?;
        Ok(self
            .header(
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )
            .body(body))
    }

    pub fn form<K: AsRef<str>, V: AsRef<str>>(self, pairs: &[(K, V)]) -> Self {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in pairs {
            serializer.append_pair(key.as_ref(), value.as_ref());
        }
        let body = serializer.finish().into_bytes();
        self.header(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        )
        .body(body)
    }
}

pub struct HttpClientResponse {
    pub(in crate::client) status: StatusCode,
    pub(in crate::client) headers: HeaderMap,
    pub(in crate::client) url: Url,
    pub(in crate::client) content_length: Option<u64>,
    pub(in crate::client) body: HttpBodyReader,
}

impl HttpClientResponse {
    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn content_length(&self) -> Option<u64> {
        self.content_length
    }

    pub fn error_for_status(self) -> Result<Self, HttpClientError> {
        if self.status.is_client_error() || self.status.is_server_error() {
            return Err(HttpClientError::HttpStatus {
                status: self.status,
                url: self.url.to_string(),
            });
        }
        Ok(self)
    }

    pub fn read_bounded(self, max_bytes: usize, subject: &str) -> Result<Vec<u8>, HttpClientError> {
        if self
            .content_length
            .is_some_and(|length| length > max_bytes as u64)
        {
            return Err(HttpClientError::BodyTooLarge {
                subject: subject.to_string(),
                max_bytes,
            });
        }
        let mut bytes = Vec::new();
        self.take((max_bytes as u64).saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| HttpClientError::Io(error.to_string()))?;
        if bytes.len() > max_bytes {
            return Err(HttpClientError::BodyTooLarge {
                subject: subject.to_string(),
                max_bytes,
            });
        }
        Ok(bytes)
    }
}

impl Read for HttpClientResponse {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.body.read(buf)
    }
}

#[cfg(feature = "client-async")]
#[derive(Clone)]
pub struct AsyncHttpClient {
    connect_timeout: Duration,
    tls: Arc<rustls::ClientConfig>,
}

#[cfg(feature = "client-async")]
impl AsyncHttpClient {
    pub fn new(connect_timeout: Duration) -> Result<Self, HttpClientError> {
        let tls = TlsStore(&[]).build()?;
        Ok(Self {
            connect_timeout,
            tls,
        })
    }

    pub async fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<AsyncHttpResponse, HttpClientError> {
        let (status, response_headers, body) = AsyncGet {
            connect_timeout: self.connect_timeout,
            tls: Arc::clone(&self.tls),
            url: url.to_string(),
            headers: headers.to_vec(),
        }
        .await?;
        Ok(AsyncHttpResponse {
            status,
            headers: response_headers,
            body,
        })
    }
}

#[cfg(feature = "client-async")]
pub struct AsyncHttpResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: hyper::body::Incoming,
}

#[cfg(feature = "client-async")]
impl AsyncHttpResponse {
    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub async fn chunk(&mut self) -> Result<Option<Bytes>, HttpClientError> {
        loop {
            let Some(frame) = self.body.frame().await else {
                return Ok(None);
            };
            let frame = frame.map_err(|error| HttpClientError::Io(error.to_string()))?;
            if let Ok(data) = frame.into_data()
                && !data.is_empty()
            {
                return Ok(Some(data));
            }
        }
    }
}
