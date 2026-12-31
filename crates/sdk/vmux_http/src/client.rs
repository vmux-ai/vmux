#[cfg(feature = "client-async")]
use std::future::{Future, IntoFuture};
use std::io::{self, Read};
#[cfg(feature = "client-async")]
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "client-async")]
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
#[cfg(feature = "client-async")]
use http_body_util::BodyExt;
#[cfg(feature = "client-async")]
use hyper::body::Incoming;
pub use url::Url;
use url::form_urlencoded;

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
pub struct ClientConfig {
    pub connect_timeout: Duration,
    pub timeout: Duration,
    pub user_agent: Option<String>,
    pub redirect: RedirectPolicy,
    pub https_only: bool,
    pub extra_root_certs_der: Vec<Vec<u8>>,
}

impl Default for ClientConfig {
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
pub struct Client {
    config: ClientConfig,
    tls: Arc<rustls::ClientConfig>,
}

impl TryFrom<ClientConfig> for Client {
    type Error = HttpClientError;

    fn try_from(config: ClientConfig) -> Result<Self, Self::Error> {
        let tls = Arc::try_from(TlsStore(&config.extra_root_certs_der))?;
        Ok(Self { config, tls })
    }
}

impl TryFrom<(&Client, ClientRequest)> for ClientResponse {
    type Error = HttpClientError;

    fn try_from((client, request): (&Client, ClientRequest)) -> Result<Self, Self::Error> {
        let mut current_method = request.method;
        let mut current_url = request.url;
        let mut current_headers = request.headers;
        let mut current_body = request.body;
        let mut history: Vec<Url> = Vec::new();
        loop {
            if client.config.https_only && current_url.scheme() != "https" {
                return Err(HttpClientError::HttpsRequired);
            }
            let response = Self::try_from(ClientWire {
                config: &client.config,
                tls: &client.tls,
                method: &current_method,
                url: &current_url,
                headers: &current_headers,
                body: &current_body,
            })?;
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
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok())
            else {
                return Ok(response);
            };
            let next_url = current_url
                .join(location)
                .map_err(|error| HttpClientError::InvalidRedirectLocation(error.to_string()))?;
            history.push(current_url.clone());
            let follow = match &client.config.redirect {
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
                current_headers.remove(header::AUTHORIZATION);
                current_headers.remove(header::COOKIE);
            }
            if response.status == StatusCode::SEE_OTHER
                || ((response.status == StatusCode::MOVED_PERMANENTLY
                    || response.status == StatusCode::FOUND)
                    && current_method == Method::POST)
            {
                current_method = Method::GET;
                current_body.clear();
                current_headers.remove(header::CONTENT_TYPE);
                current_headers.remove(header::CONTENT_LENGTH);
            }
            current_url = next_url;
        }
    }
}

#[derive(Clone, Debug)]
pub struct ClientRequest {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl From<(Method, Url)> for ClientRequest {
    fn from((method, url): (Method, Url)) -> Self {
        Self {
            method,
            url,
            headers: HeaderMap::new(),
            body: Vec::new(),
        }
    }
}

impl From<Url> for ClientRequest {
    fn from(url: Url) -> Self {
        Self::from((Method::GET, url))
    }
}

impl From<(Self, HeaderName, HeaderValue)> for ClientRequest {
    fn from((mut request, name, value): (Self, HeaderName, HeaderValue)) -> Self {
        request.headers.insert(name, value);
        request
    }
}

impl TryFrom<(Self, &str)> for ClientRequest {
    type Error = HttpClientError;

    fn try_from((request, token): (Self, &str)) -> Result<Self, Self::Error> {
        let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| HttpClientError::InvalidBearerAuth)?;
        value.set_sensitive(true);
        Ok(Self::from((request, header::AUTHORIZATION, value)))
    }
}

impl From<(Self, Vec<u8>)> for ClientRequest {
    fn from((mut request, body): (Self, Vec<u8>)) -> Self {
        request.body = body;
        request
    }
}

impl TryFrom<(ClientRequest, &str, &str)> for ClientRequest {
    type Error = HttpClientError;

    fn try_from((request, name, value): (ClientRequest, &str, &str)) -> Result<Self, Self::Error> {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| HttpClientError::InvalidHeaderName(name.to_string()))?;
        let header_value =
            HeaderValue::from_str(value).map_err(|_| HttpClientError::InvalidHeaderValue {
                name: name.to_string(),
            })?;
        Ok(Self::from((request, header_name, header_value)))
    }
}

impl<K: AsRef<str>, V: AsRef<str>> From<(ClientRequest, &[(K, V)])> for ClientRequest {
    fn from((request, pairs): (ClientRequest, &[(K, V)])) -> Self {
        let mut serializer = form_urlencoded::Serializer::new(String::new());
        for (key, value) in pairs {
            serializer.append_pair(key.as_ref(), value.as_ref());
        }
        let body = serializer.finish().into_bytes();
        let request = Self::from((
            request,
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        ));
        Self::from((request, body))
    }
}

pub struct ClientResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub url: Url,
    pub content_length: Option<u64>,
    pub(in crate::client) body: HttpBodyReader,
}

pub struct BoundedResponse<'a>(pub ClientResponse, pub usize, pub &'a str);

impl TryFrom<BoundedResponse<'_>> for Vec<u8> {
    type Error = HttpClientError;

    fn try_from(
        BoundedResponse(response, max_bytes, subject): BoundedResponse<'_>,
    ) -> Result<Self, Self::Error> {
        if response
            .content_length
            .is_some_and(|length| length > max_bytes as u64)
        {
            return Err(HttpClientError::BodyTooLarge {
                subject: subject.to_string(),
                max_bytes,
            });
        }
        let mut bytes = Self::new();
        response
            .take((max_bytes as u64).saturating_add(1))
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

impl Read for ClientResponse {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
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
impl TryFrom<Duration> for AsyncHttpClient {
    type Error = HttpClientError;

    fn try_from(connect_timeout: Duration) -> Result<Self, Self::Error> {
        let tls = Arc::try_from(TlsStore(&[]))?;
        Ok(Self {
            connect_timeout,
            tls,
        })
    }
}

#[cfg(feature = "client-async")]
pub struct AsyncHttpGet {
    pub client: AsyncHttpClient,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[cfg(feature = "client-async")]
impl IntoFuture for AsyncHttpGet {
    type Output = Result<AsyncHttpResponse, HttpClientError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (status, response_headers, body) = AsyncGet {
                connect_timeout: self.client.connect_timeout,
                tls: Arc::clone(&self.client.tls),
                url: self.url,
                headers: self.headers,
            }
            .await?;
            Ok(AsyncHttpResponse {
                status,
                headers: response_headers,
                body,
            })
        })
    }
}

#[cfg(feature = "client-async")]
pub struct AsyncHttpResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    body: Incoming,
}

#[cfg(feature = "client-async")]
impl<'a> IntoFuture for &'a mut AsyncHttpResponse {
    type Output = Result<Option<Bytes>, HttpClientError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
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
        })
    }
}
