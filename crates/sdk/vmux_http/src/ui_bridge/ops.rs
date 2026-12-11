use bevy_ecs::prelude::{Component, Entity};

use crate::HttpRequest;

pub(super) const DEFAULT_MAX_EVENT_BYTES: usize = 256 * 1024;
pub(super) const TOKEN_HEADER: &str = "x-vmux-token";

#[derive(Component, Clone, Debug)]
pub struct UiHttpBridge {
    pub page: Entity,
    pub page_url: String,
    pub token: String,
    pub allowed_origins: Vec<String>,
    pub allow_remote: bool,
    pub max_event_bytes: usize,
}

struct LoopbackHost<'a>(&'a str);

impl LoopbackHost<'_> {
    fn is_valid(self) -> bool {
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

#[derive(Clone, Copy)]
pub struct UiHttpBridgeOps<'a>(pub &'a UiHttpBridge);

impl UiHttpBridgeOps<'_> {
    pub fn generate_token() -> String {
        let first = uuid::Uuid::new_v4().simple();
        let second = uuid::Uuid::new_v4().simple();
        format!("{first}{second}")
    }

    #[allow(clippy::new_ret_no_self)]
    pub fn new(page: Entity, page_url: impl Into<String>) -> UiHttpBridge {
        UiHttpBridge {
            page,
            page_url: page_url.into(),
            token: Self::generate_token(),
            allowed_origins: Vec::new(),
            allow_remote: false,
            max_event_bytes: DEFAULT_MAX_EVENT_BYTES,
        }
    }

    pub fn verify_token(self, request: &HttpRequest) -> bool {
        if self.0.token.is_empty() {
            return false;
        }
        let header_str = |name| request.headers.get(name).and_then(|v| v.to_str().ok());
        let candidate = header_str(http::header::HeaderName::from_static(TOKEN_HEADER))
            .or_else(|| header_str(http::header::AUTHORIZATION)?.strip_prefix("Bearer "));
        let Some(candidate) = candidate else {
            return false;
        };
        let (expected, actual) = (self.0.token.as_bytes(), candidate.as_bytes());
        let mut diff = expected.len() ^ actual.len();
        for index in 0..expected.len().min(actual.len()) {
            diff |= usize::from(expected[index] ^ actual[index]);
        }
        diff == 0
    }

    pub fn is_allowed_host(self, request: &HttpRequest) -> bool {
        if self.0.allow_remote {
            return true;
        }
        if request.remote_addr.is_some_and(|a| !a.ip().is_loopback()) {
            return false;
        }
        let Some(host_header) = request
            .headers
            .get(http::header::HOST)
            .and_then(|v| v.to_str().ok())
        else {
            return request.remote_addr.is_none();
        };
        LoopbackHost(host_header).is_valid()
    }

    #[allow(clippy::result_unit_err)]
    pub fn resolve_origin(self, request: &HttpRequest) -> Result<Option<String>, ()> {
        let mut origins = request.headers.get_all(http::header::ORIGIN).iter();
        let Some(first) = origins.next() else {
            return Ok(None);
        };
        if origins.next().is_some() {
            return Err(());
        }
        let origin = first.to_str().map_err(|_| ())?.trim();
        if self
            .0
            .allowed_origins
            .iter()
            .any(|allowed| allowed == origin)
        {
            return Ok(Some(origin.to_string()));
        }
        if !self.0.allow_remote {
            let host = request
                .headers
                .get(http::header::HOST)
                .and_then(|v| v.to_str().ok())
                .map(str::trim);
            if host.is_some_and(|h| {
                origin.eq_ignore_ascii_case(&format!("http://{h}"))
                    || origin.eq_ignore_ascii_case(&format!("https://{h}"))
            }) {
                return Ok(Some(origin.to_string()));
            }
        } else if let Ok(page_uri) = self.0.page_url.parse::<http::Uri>()
            && let (Some(scheme), Some(authority)) = (page_uri.scheme_str(), page_uri.authority())
            && origin.eq_ignore_ascii_case(&format!("{scheme}://{authority}"))
        {
            return Ok(Some(origin.to_string()));
        }
        Err(())
    }
}
