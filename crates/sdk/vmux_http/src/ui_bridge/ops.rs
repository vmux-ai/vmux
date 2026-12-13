use std::net::SocketAddr;

use bevy_ecs::prelude::{ChildOf, Commands, Component, Entity, Name, Res, Resource};
use serde::Deserialize;
use vmux_api::{BinEvent, PageReady, UiEventPermissions};
use vmux_ecs::{
    PageMetadata, RegisteredUiPermissions, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcReady, UiWireFormat,
};

use crate::{HttpRequest, HttpResponse, HttpServer, StatusCode};

use super::UiHttpOutbox;

pub(super) const DEFAULT_MAX_EVENT_BYTES: usize = 256 * 1024;
pub(super) const DEFAULT_PAGE_URL: &str = "http://127.0.0.1/";
pub(super) const TOKEN_HEADER: &str = "x-vmux-token";

#[derive(Resource, Clone, Debug)]
pub struct UiHttpBridgeConfig {
    pub addr: SocketAddr,
    pub title: String,
    pub page_url: &'static str,
    pub permissions: &'static [&'static str],
    pub token: Option<String>,
    pub allowed_origins: Vec<String>,
    pub allow_remote: bool,
    pub max_event_bytes: usize,
}

impl Default for UiHttpBridgeConfig {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], 3030)),
            title: String::from("Vmux App"),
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

pub(super) struct EventBodyDecoder<'a>(pub(super) &'a HttpRequest);

impl EventBodyDecoder<'_> {
    pub(super) fn decode(self, max_bytes: usize) -> Result<(String, Vec<u8>), Box<HttpResponse>> {
        if self.0.body.len() > max_bytes {
            return Err(Box::new(HttpResponse::text(
                StatusCode::PAYLOAD_TOO_LARGE,
                "event body too large",
            )));
        }
        let parsed = serde_json::from_slice::<IncomingUiEventBody>(&self.0.body).map_err(|_| {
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
        Ok((parsed.id, payload))
    }
}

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

pub(super) fn bind_bridge(
    config: Res<UiHttpBridgeConfig>,
    registered: Option<Res<RegisteredUiPermissions>>,
    mut commands: Commands,
) {
    let page = commands
        .spawn((
            PageMetadata {
                title: config.title.clone(),
                url: config.page_url.to_string(),
                icon: vmux_api::PageIcon::None,
                bg_color: None,
            },
            UiEventPermissions {
                url: config.page_url,
                owns_subtree: false,
                permissions: &[PageReady::PERMISSION],
            },
            UiIpcReady,
            UiWireFormat::Json,
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
        ))
        .id();
    if !config.permissions.is_empty() {
        commands.spawn((
            ChildOf(page),
            UiEventPermissions {
                url: config.page_url,
                owns_subtree: false,
                permissions: config.permissions,
            },
        ));
    }
    if let Some(registered) = registered {
        for &permissions in &registered.0 {
            commands.spawn((
                ChildOf(page),
                UiEventPermissions {
                    url: config.page_url,
                    owns_subtree: false,
                    permissions,
                },
            ));
        }
    }
    let mut bridge = UiHttpBridgeOps::new(page, config.page_url);
    if let Some(token) = &config.token
        && !token.is_empty()
    {
        bridge.token = token.clone();
    }
    bridge.allowed_origins = config.allowed_origins.clone();
    bridge.allow_remote = config.allow_remote;
    bridge.max_event_bytes = config.max_event_bytes;
    commands.spawn((
        Name::new(format!("{} HTTP Bridge", config.title)),
        HttpServer::bind(config.addr),
        bridge,
        UiHttpOutbox::default(),
    ));
}
