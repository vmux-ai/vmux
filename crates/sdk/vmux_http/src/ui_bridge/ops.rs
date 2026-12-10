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

#[derive(Clone, Copy)]
pub struct UiHttpBridgeOps<'a>(pub &'a UiHttpBridge);

impl UiHttpBridgeOps<'_> {
    pub fn generate_token() -> String {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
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
        let candidate = request
            .headers
            .get(TOKEN_HEADER)
            .and_then(|value| value.to_str().ok())
            .or_else(|| {
                request
                    .headers
                    .get(http::header::AUTHORIZATION)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.strip_prefix("Bearer "))
            });
        let Some(candidate) = candidate else {
            return false;
        };
        let expected = self.0.token.as_bytes();
        let actual = candidate.as_bytes();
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
        if request
            .remote_addr
            .is_some_and(|addr| !addr.ip().is_loopback())
        {
            return false;
        }
        let Some(host_header) = request
            .headers
            .get(http::header::HOST)
            .and_then(|value| value.to_str().ok())
        else {
            return request.remote_addr.is_none();
        };
        let host = if let Some(rest) = host_header.strip_prefix('[') {
            rest.split_once(']').map(|(ipv6, _)| ipv6).unwrap_or("")
        } else {
            host_header
                .split_once(':')
                .map(|(name, _)| name)
                .unwrap_or(host_header)
        };
        host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
    }

    #[allow(clippy::result_unit_err)]
    pub fn resolve_origin(self, request: &HttpRequest) -> Result<Option<String>, ()> {
        let Some(origin) = request
            .headers
            .get(http::header::ORIGIN)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
        else {
            return Ok(None);
        };
        if self
            .0
            .allowed_origins
            .iter()
            .any(|allowed| allowed == origin)
        {
            return Ok(Some(origin.to_string()));
        }
        if let Some(host) = request
            .headers
            .get(http::header::HOST)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            && (origin.eq_ignore_ascii_case(&format!("http://{host}"))
                || origin.eq_ignore_ascii_case(&format!("https://{host}")))
        {
            return Ok(Some(origin.to_string()));
        }
        Err(())
    }
}
