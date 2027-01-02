use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Mutex;

use bevy_ecs::prelude::Resource;
use serde_json::Value;
use url::Url;
use vmux_http::client::{Client, ClientRequest, ClientResponse as Response};
use vmux_http::{Method, StatusCode};
use vmux_path::EnvText;

use crate::mcp_config::AuthSpec;
use crate::mcp_oauth::OauthFlow;
use crate::proxy::{MAX_EVENT_BYTES, SseFramePump};

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct McpEnvConfig {
    pub(crate) vars: BTreeMap<String, String>,
    pub(crate) inherit_process: bool,
}

pub(crate) struct ProcessMcpEnv;

impl From<ProcessMcpEnv> for McpEnvConfig {
    fn from(_: ProcessMcpEnv) -> Self {
        Self {
            vars: BTreeMap::new(),
            inherit_process: true,
        }
    }
}

pub(crate) struct EnvValue(pub(crate) Option<String>);

impl From<(&McpEnvConfig, &str)> for EnvValue {
    fn from((config, key): (&McpEnvConfig, &str)) -> Self {
        Self(config.vars.get(key).cloned().or_else(|| {
            config
                .inherit_process
                .then(|| EnvText::from(key).0)
                .flatten()
        }))
    }
}

pub(crate) struct ProxyHeaderBuilder {
    server_id: String,
    oauth: Option<OauthFlow>,
    env: McpEnvConfig,
}

impl From<(String, Option<OauthFlow>)> for ProxyHeaderBuilder {
    fn from((server_id, oauth): (String, Option<OauthFlow>)) -> Self {
        Self {
            server_id,
            oauth,
            env: McpEnvConfig::from(ProcessMcpEnv),
        }
    }
}

pub(crate) struct HeaderBuildRequest<'a> {
    pub(crate) builder: &'a ProxyHeaderBuilder,
    pub(crate) url: &'a str,
    pub(crate) headers: &'a BTreeMap<String, String>,
    pub(crate) header_env: &'a BTreeMap<String, String>,
    pub(crate) bearer_env: Option<&'a str>,
    pub(crate) is_oauth: bool,
    pub(crate) force_refresh: bool,
}

pub(crate) struct BuiltProxyHeaders(pub(crate) Vec<(String, String)>);

impl TryFrom<&HeaderBuildRequest<'_>> for BuiltProxyHeaders {
    type Error = String;

    fn try_from(req: &HeaderBuildRequest<'_>) -> Result<Self, Self::Error> {
        let mut resolved = req.headers.clone();
        for (name, variable) in req.header_env {
            if let Some(value) = EnvValue::from((&req.builder.env, variable.as_str())).0 {
                resolved.retain(|existing, _| !existing.eq_ignore_ascii_case(name));
                resolved.insert(name.clone(), value);
            }
        }
        if let Some(variable) = req.bearer_env
            && let Some(value) = EnvValue::from((&req.builder.env, variable)).0
        {
            resolved.retain(|name, _| !name.eq_ignore_ascii_case("authorization"));
            resolved.insert("Authorization".to_string(), format!("Bearer {value}"));
        }
        if req.is_oauth {
            let oauth = req
                .builder
                .oauth
                .as_ref()
                .ok_or_else(|| "OAuth flow is unavailable".to_string())?;
            let token = crate::mcp_oauth::OauthAccessToken::try_from((
                oauth,
                req.builder.server_id.as_str(),
                req.url,
                req.force_refresh,
            ))
            .map_err(|error| error.to_string())?
            .0;
            resolved.retain(|name, _| !name.eq_ignore_ascii_case("authorization"));
            resolved.insert("Authorization".to_string(), format!("Bearer {token}"));
        }
        Ok(Self(resolved.into_iter().collect()))
    }
}

struct HttpResponseParser {
    max_bytes: u64,
}

struct ParsedHttpResponse {
    session: Option<String>,
    status: StatusCode,
    frames: Vec<Value>,
}

impl TryFrom<(HttpResponseParser, Response)> for ParsedHttpResponse {
    type Error = String;

    fn try_from(
        (parser, mut response): (HttpResponseParser, Response),
    ) -> Result<Self, Self::Error> {
        let session = response
            .headers
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let status = response.status;
        let content_type = response
            .headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut bytes = Vec::new();
        (&mut response)
            .take(parser.max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > parser.max_bytes {
            return Err("MCP HTTP response exceeds size limit".to_string());
        }
        let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("MCP HTTP error ({status}): {text}"));
        }
        let frames = if status == StatusCode::ACCEPTED || text.trim().is_empty() {
            Vec::new()
        } else if content_type.contains("text/event-stream") {
            crate::proxy::SseFrames::try_from((
                &SseFramePump {
                    max_bytes: MAX_EVENT_BYTES,
                },
                text.as_str(),
            ))?
            .0
        } else {
            let value: Value = serde_json::from_str(&text)
                .map_err(|error| format!("invalid MCP JSON response: {error}"))?;
            vec![value]
        };
        Ok(Self {
            session,
            status,
            frames,
        })
    }
}

pub(crate) struct HttpRelay {
    pub(crate) headers: ProxyHeaderBuilder,
    client: Client,
    session_id: Mutex<Option<String>>,
}

impl From<(ProxyHeaderBuilder, Client)> for HttpRelay {
    fn from((headers, client): (ProxyHeaderBuilder, Client)) -> Self {
        Self {
            headers,
            client,
            session_id: Mutex::new(None),
        }
    }
}

#[cfg(test)]
impl HttpRelay {
    pub(super) fn session_id(&self) -> Option<String> {
        self.session_id
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(super) fn oauth(&self) -> Option<&OauthFlow> {
        self.headers.oauth.as_ref()
    }
}

pub(crate) struct HttpRelayPost<'a> {
    pub(crate) relay: &'a HttpRelay,
    pub(crate) post_url: &'a str,
    pub(crate) resource_url: &'a str,
    pub(crate) headers: &'a BTreeMap<String, String>,
    pub(crate) header_env: &'a BTreeMap<String, String>,
    pub(crate) bearer_env: Option<&'a str>,
    pub(crate) auth: &'a AuthSpec,
    pub(crate) body: &'a str,
}

pub(crate) struct RelayResponseFrames(pub(crate) Vec<Value>);

impl TryFrom<HttpRelayPost<'_>> for RelayResponseFrames {
    type Error = String;

    fn try_from(post: HttpRelayPost<'_>) -> Result<Self, Self::Error> {
        let is_oauth = matches!(post.auth, AuthSpec::OAuth { .. });
        let mut response = RelayHttpResponse::try_from((&post, is_oauth, false))?.0;
        if response.status == StatusCode::UNAUTHORIZED && is_oauth {
            response = RelayHttpResponse::try_from((&post, true, true))?.0;
        }
        let parsed = ParsedHttpResponse::try_from((
            HttpResponseParser {
                max_bytes: MAX_EVENT_BYTES as u64,
            },
            response,
        ))?;
        if let Some(session) = parsed.session {
            *post
                .relay
                .session_id
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(session);
        } else if parsed.status == StatusCode::NOT_FOUND {
            *post
                .relay
                .session_id
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
        Ok(Self(parsed.frames))
    }
}

struct RelayHttpResponse(Response);

impl TryFrom<(&HttpRelayPost<'_>, bool, bool)> for RelayHttpResponse {
    type Error = String;

    fn try_from(
        (post, is_oauth, force_refresh): (&HttpRelayPost<'_>, bool, bool),
    ) -> Result<Self, Self::Error> {
        let parsed = Url::parse(post.post_url).map_err(|e| e.to_string())?;
        let mut request = ClientRequest::try_from((
            ClientRequest::from((Method::POST, parsed)),
            "Content-Type",
            "application/json",
        ))
        .and_then(|req| {
            ClientRequest::try_from((req, "Accept", "application/json, text/event-stream"))
        })
        .map_err(|e| e.to_string())?;
        if let Some(session_id) = post
            .relay
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
        {
            request = ClientRequest::try_from((request, "Mcp-Session-Id", session_id))
                .map_err(|e| e.to_string())?;
        }
        let built = BuiltProxyHeaders::try_from(&HeaderBuildRequest {
            builder: &post.relay.headers,
            url: post.resource_url,
            headers: post.headers,
            header_env: post.header_env,
            bearer_env: post.bearer_env,
            is_oauth,
            force_refresh,
        })?;
        for (name, value) in built.0 {
            request = ClientRequest::try_from((request, name.as_str(), value.as_str()))
                .map_err(|e| e.to_string())?;
        }
        Response::try_from((
            &post.relay.client,
            ClientRequest::from((request, post.body.as_bytes().to_vec())),
        ))
        .map(Self)
        .map_err(|e| e.to_string())
    }
}
