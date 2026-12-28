use bevy_ecs::prelude::{Component, Entity};
use http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    CACHE_CONTROL, VARY,
};
use serde::Deserialize;

use crate::{HeaderName, HeaderValue, HttpCall, HttpRequest, HttpResponse, Method, StatusCode};

use super::WebSessionOutbox;
use super::poll::PollResponseJson;

pub(super) const DEFAULT_MAX_EVENT_BYTES: usize = 256 * 1024;
const DEFAULT_PAGE_URL: &str = "http://127.0.0.1/";
pub(super) const TOKEN_HEADER: &str = "x-vmux-token";

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WebSessionConfig {
    pub title: String,
    pub page_url: &'static str,
    pub permissions: &'static [&'static str],
    pub token: Option<String>,
    pub allowed_origins: Vec<String>,
    pub allow_remote: bool,
    pub max_event_bytes: usize,
}

impl Default for WebSessionConfig {
    fn default() -> Self {
        Self {
            title: String::from("Vmux Web App"),
            page_url: DEFAULT_PAGE_URL,
            permissions: &[],
            token: None,
            allowed_origins: Vec::new(),
            allow_remote: false,
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
        }
    }
}

#[derive(Deserialize)]
struct IncomingUiEventBody {
    id: String,
    #[serde(default)]
    payload: serde_json::Value,
}

pub(super) struct DecodedEventBody {
    pub(super) id: String,
    pub(super) payload: Vec<u8>,
}

impl TryFrom<(&HttpRequest, usize)> for DecodedEventBody {
    type Error = Box<HttpResponse>;

    fn try_from((request, max_bytes): (&HttpRequest, usize)) -> Result<Self, Self::Error> {
        if request.body.len() > max_bytes {
            return Err(Box::new(HttpResponse::text(
                StatusCode::PAYLOAD_TOO_LARGE,
                "event body too large",
            )));
        }
        let parsed =
            serde_json::from_slice::<IncomingUiEventBody>(&request.body).map_err(|_| {
                Box::new(HttpResponse::text(
                    StatusCode::BAD_REQUEST,
                    "invalid event json",
                ))
            })?;
        let value = if parsed.payload.is_null() {
            serde_json::json!({})
        } else {
            parsed.payload
        };
        let payload = serde_json::to_vec(&value).map_err(|_| {
            Box::new(HttpResponse::text(
                StatusCode::BAD_REQUEST,
                "invalid payload",
            ))
        })?;
        Ok(Self {
            id: parsed.id,
            payload,
        })
    }
}

#[derive(Component, Clone, Debug)]
pub struct WebSession {
    pub page: Entity,
    pub page_url: String,
    pub token: String,
    pub allowed_origins: Vec<String>,
    pub allow_remote: bool,
    pub max_event_bytes: usize,
}

struct LoopbackHost<'a>(&'a str);

impl LoopbackHost<'_> {
    fn is_valid(&self) -> bool {
        let host_header = self.0.trim();
        let (host, port) = if let Some(rest) = host_header.strip_prefix('[') {
            let Some((ipv6, trailing)) = rest.split_once(']') else {
                return false;
            };
            let port = match trailing {
                "" => None,
                after => match after.strip_prefix(':') {
                    Some(p) => Some(p),
                    None => return false,
                },
            };
            (ipv6, port)
        } else if let Some((h, p)) = host_header.split_once(':') {
            (h, Some(p))
        } else {
            (host_header, None)
        };
        if let Some(port) = port
            && (port.is_empty() || port.parse::<u16>().is_err())
        {
            return false;
        }
        host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
    }
}

impl From<(Entity, String)> for WebSession {
    fn from((page, page_url): (Entity, String)) -> Self {
        let first = uuid::Uuid::new_v4().simple();
        let second = uuid::Uuid::new_v4().simple();
        Self {
            page,
            page_url,
            token: format!("{first}{second}"),
            allowed_origins: Vec::new(),
            allow_remote: false,
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
        }
    }
}

impl From<(Entity, &str)> for WebSession {
    fn from((page, page_url): (Entity, &str)) -> Self {
        Self::from((page, page_url.to_owned()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllowedWebHost;

impl TryFrom<(&WebSession, &HttpRequest)> for AllowedWebHost {
    type Error = &'static str;

    fn try_from((session, request): (&WebSession, &HttpRequest)) -> Result<Self, Self::Error> {
        if session.allow_remote {
            return Ok(Self);
        }
        if request.remote_addr.is_some_and(|a| !a.ip().is_loopback()) {
            return Err("forbidden host");
        }
        let Some(host_header) = request
            .headers
            .get(http::header::HOST)
            .and_then(|v| v.to_str().ok())
        else {
            return if request.remote_addr.is_none() {
                Ok(Self)
            } else {
                Err("forbidden host")
            };
        };
        if LoopbackHost(host_header).is_valid() {
            Ok(Self)
        } else {
            Err("forbidden host")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VerifiedToken;

impl TryFrom<(&WebSession, &HttpRequest)> for VerifiedToken {
    type Error = &'static str;

    fn try_from((session, request): (&WebSession, &HttpRequest)) -> Result<Self, Self::Error> {
        if session.token.is_empty() {
            return Err("unauthorized");
        }
        let header_str = |name| request.headers.get(name).and_then(|v| v.to_str().ok());
        let candidate = header_str(http::header::HeaderName::from_static(TOKEN_HEADER))
            .or_else(|| header_str(http::header::AUTHORIZATION)?.strip_prefix("Bearer "));
        let Some(candidate) = candidate else {
            return Err("unauthorized");
        };
        let (expected, actual) = (session.token.as_bytes(), candidate.as_bytes());
        let mut diff = expected.len() ^ actual.len();
        for index in 0..expected.len().min(actual.len()) {
            diff |= usize::from(expected[index] ^ actual[index]);
        }
        if diff == 0 {
            Ok(Self)
        } else {
            Err("unauthorized")
        }
    }
}

pub(super) struct ResolvedOrigin(pub(super) Option<String>);

impl TryFrom<(&WebSession, &HttpRequest)> for ResolvedOrigin {
    type Error = &'static str;

    fn try_from((session, request): (&WebSession, &HttpRequest)) -> Result<Self, Self::Error> {
        let mut origins = request.headers.get_all(http::header::ORIGIN).iter();
        let Some(first) = origins.next() else {
            return Ok(Self(None));
        };
        if origins.next().is_some() {
            return Err("multiple origin headers");
        }
        let origin = first.to_str().map_err(|_| "invalid origin header")?.trim();
        if session
            .allowed_origins
            .iter()
            .any(|allowed| allowed == origin)
        {
            return Ok(Self(Some(origin.to_string())));
        }
        if !session.allow_remote {
            let host = request
                .headers
                .get(http::header::HOST)
                .and_then(|v| v.to_str().ok())
                .map(str::trim);
            if host.is_some_and(|h| {
                origin.eq_ignore_ascii_case(&format!("http://{h}"))
                    || origin.eq_ignore_ascii_case(&format!("https://{h}"))
            }) {
                return Ok(Self(Some(origin.to_string())));
            }
        } else if let Ok(page_uri) = session.page_url.parse::<http::Uri>()
            && let (Some(scheme), Some(authority)) = (page_uri.scheme_str(), page_uri.authority())
            && origin.eq_ignore_ascii_case(&format!("{scheme}://{authority}"))
        {
            return Ok(Self(Some(origin.to_string())));
        }
        Err("forbidden origin")
    }
}

pub(super) struct BridgeResponse(pub(super) HttpResponse);

impl From<(Option<&str>, HttpResponse)> for BridgeResponse {
    fn from((origin, response): (Option<&str>, HttpResponse)) -> Self {
        let mut response = response
            .with_header(CACHE_CONTROL, HeaderValue::from_static("no-store"))
            .with_header(
                HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            );
        if let Some(origin) = origin {
            response = response
                .with_header(ACCESS_CONTROL_ALLOW_ORIGIN, origin)
                .with_header(VARY, HeaderValue::from_static("Origin"))
                .with_header(
                    ACCESS_CONTROL_ALLOW_METHODS,
                    HeaderValue::from_static("GET, POST, OPTIONS"),
                )
                .with_header(
                    ACCESS_CONTROL_ALLOW_HEADERS,
                    HeaderValue::from_static("content-type, authorization, x-vmux-token"),
                );
        }
        Self(response)
    }
}

impl From<Option<&str>> for BridgeResponse {
    fn from(origin: Option<&str>) -> Self {
        let body = HttpResponse::json(StatusCode::OK, &serde_json::json!({ "ok": true }))
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        Self::from((origin, body))
    }
}

impl From<(Option<&str>, u64, &WebSessionOutbox)> for BridgeResponse {
    fn from((origin, since, outbox): (Option<&str>, u64, &WebSessionOutbox)) -> Self {
        let PollResponseJson(payload) = PollResponseJson::from((outbox, since));
        let body = HttpResponse::json(StatusCode::OK, &payload)
            .unwrap_or_else(|_| HttpResponse::internal_error("encode failed"));
        Self::from((origin, body))
    }
}

pub(super) struct AuthorizedOrigin(pub(super) Option<String>);

impl TryFrom<(&WebSession, &HttpCall)> for AuthorizedOrigin {
    type Error = BridgeResponse;

    fn try_from((bridge, request): (&WebSession, &HttpCall)) -> Result<Self, BridgeResponse> {
        if AllowedWebHost::try_from((bridge, &request.0)).is_err() {
            return Err(BridgeResponse::from((
                None,
                HttpResponse::text(StatusCode::FORBIDDEN, "forbidden host"),
            )));
        }
        let Ok(ResolvedOrigin(origin)) = ResolvedOrigin::try_from((bridge, &request.0)) else {
            return Err(BridgeResponse::from((
                None,
                HttpResponse::text(StatusCode::FORBIDDEN, "forbidden origin"),
            )));
        };
        if request.method == Method::OPTIONS {
            return Err(BridgeResponse::from((
                origin.as_deref(),
                HttpResponse::new(StatusCode::NO_CONTENT),
            )));
        }
        if VerifiedToken::try_from((bridge, &request.0)).is_err() {
            return Err(BridgeResponse::from((
                origin.as_deref(),
                HttpResponse::text(StatusCode::UNAUTHORIZED, "unauthorized"),
            )));
        }
        Ok(Self(origin))
    }
}
