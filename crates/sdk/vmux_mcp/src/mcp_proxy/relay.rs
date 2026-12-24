use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Mutex;

use serde_json::Value;
use url::Url;
use vmux_http::StatusCode;
use vmux_http::client::{HttpClient as Client, HttpClientRequest, HttpClientResponse as Response};

use crate::mcp_config::McpAuthSpec;
use crate::mcp_oauth::McpOauthFlow;
use crate::proxy::{MAX_EVENT_BYTES, SseFramePump};

#[derive(bevy_ecs::prelude::Resource, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct McpEnvConfig {
    pub(crate) vars: BTreeMap<String, String>,
}

pub(crate) struct ProcessMcpEnv;

impl From<ProcessMcpEnv> for McpEnvConfig {
    fn from(_: ProcessMcpEnv) -> Self {
        Self {
            vars: std::env::vars().collect(),
        }
    }
}

pub(crate) struct ProxyHeaderBuilder {
    server_id: String,
    oauth: Option<McpOauthFlow>,
    env: McpEnvConfig,
}

impl ProxyHeaderBuilder {
    pub(super) fn new(server_id: String, oauth: Option<McpOauthFlow>) -> Self {
        Self {
            server_id,
            oauth,
            env: McpEnvConfig::from(ProcessMcpEnv),
        }
    }

    pub(crate) fn build(
        &self,
        url: &str,
        headers: &BTreeMap<String, String>,
        header_env: &BTreeMap<String, String>,
        bearer_env: Option<&str>,
        is_oauth: bool,
        force_refresh: bool,
    ) -> Result<Vec<(String, String)>, String> {
        let mut resolved = headers.clone();
        for (name, variable) in header_env {
            if let Some(value) = self.env.vars.get(variable) {
                resolved.retain(|existing, _| !existing.eq_ignore_ascii_case(name));
                resolved.insert(name.clone(), value.clone());
            }
        }
        if let Some(variable) = bearer_env
            && let Some(value) = self.env.vars.get(variable)
        {
            resolved.retain(|name, _| !name.eq_ignore_ascii_case("authorization"));
            resolved.insert("Authorization".to_string(), format!("Bearer {value}"));
        }
        if is_oauth {
            let oauth = self
                .oauth
                .as_ref()
                .ok_or_else(|| "OAuth flow is unavailable".to_string())?;
            let token = oauth
                .access_token(&self.server_id, url, force_refresh)
                .map_err(|error| error.to_string())?;
            resolved.retain(|name, _| !name.eq_ignore_ascii_case("authorization"));
            resolved.insert("Authorization".to_string(), format!("Bearer {token}"));
        }
        Ok(resolved.into_iter().collect())
    }
}

struct HttpResponseParser {
    max_bytes: u64,
}

impl HttpResponseParser {
    fn parse(
        &self,
        mut response: Response,
    ) -> Result<(Option<String>, StatusCode, Vec<Value>), String> {
        let session = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let status = response.status();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut bytes = Vec::new();
        (&mut response)
            .take(self.max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > self.max_bytes {
            return Err("MCP HTTP response exceeds size limit".to_string());
        }
        let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("MCP HTTP error ({status}): {text}"));
        }
        let frames = if status == StatusCode::ACCEPTED || text.trim().is_empty() {
            Vec::new()
        } else if content_type.contains("text/event-stream") {
            SseFramePump {
                max_bytes: MAX_EVENT_BYTES,
            }
            .parse_frames(&text)?
        } else {
            let value: Value = serde_json::from_str(&text)
                .map_err(|error| format!("invalid MCP JSON response: {error}"))?;
            vec![value]
        };
        Ok((session, status, frames))
    }
}

pub(crate) struct HttpRelay {
    pub(crate) headers: ProxyHeaderBuilder,
    client: Client,
    session_id: Mutex<Option<String>>,
}

impl HttpRelay {
    pub(super) fn new(headers: ProxyHeaderBuilder, client: Client) -> Self {
        Self {
            headers,
            client,
            session_id: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub(super) fn session_id(&self) -> Option<String> {
        self.session_id
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    #[cfg(test)]
    pub(super) fn oauth(&self) -> Option<&McpOauthFlow> {
        self.headers.oauth.as_ref()
    }

    pub(crate) fn post_http(
        &self,
        post_url: &str,
        resource_url: &str,
        headers: &BTreeMap<String, String>,
        header_env: &BTreeMap<String, String>,
        bearer_env: Option<&str>,
        auth: &McpAuthSpec,
        body: &str,
    ) -> Result<Vec<Value>, String> {
        let is_oauth = matches!(auth, McpAuthSpec::OAuth { .. });
        let post = RelayPost {
            post_url,
            resource_url,
            headers,
            header_env,
            bearer_env,
            body,
        };
        let mut response = self.send_once(&post, is_oauth, false)?;
        if response.status() == StatusCode::UNAUTHORIZED && is_oauth {
            response = self.send_once(&post, true, true)?;
        }
        let parser = HttpResponseParser {
            max_bytes: MAX_EVENT_BYTES as u64,
        };
        let (session, status, frames) = parser.parse(response)?;
        if let Some(session) = session {
            *self.session_id.lock().unwrap_or_else(|e| e.into_inner()) = Some(session);
        } else if status == StatusCode::NOT_FOUND {
            *self.session_id.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        Ok(frames)
    }

    fn send_once(
        &self,
        post: &RelayPost<'_>,
        is_oauth: bool,
        force_refresh: bool,
    ) -> Result<Response, String> {
        let parsed = Url::parse(post.post_url).map_err(|e| e.to_string())?;
        let mut request = HttpClientRequest::post(parsed)
            .header_str("Content-Type", "application/json")
            .and_then(|req| req.header_str("Accept", "application/json, text/event-stream"))
            .map_err(|e| e.to_string())?;
        if let Some(session_id) = self
            .session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
        {
            request = request
                .header_str("Mcp-Session-Id", session_id)
                .map_err(|e| e.to_string())?;
        }
        for (name, value) in self.headers.build(
            post.resource_url,
            post.headers,
            post.header_env,
            post.bearer_env,
            is_oauth,
            force_refresh,
        )? {
            request = request
                .header_str(&name, &value)
                .map_err(|e| e.to_string())?;
        }
        self.client
            .send(request.body(post.body.as_bytes().to_vec()))
            .map_err(|e| e.to_string())
    }
}

struct RelayPost<'a> {
    post_url: &'a str,
    resource_url: &'a str,
    headers: &'a BTreeMap<String, String>,
    header_env: &'a BTreeMap<String, String>,
    bearer_env: Option<&'a str>,
    body: &'a str,
}
