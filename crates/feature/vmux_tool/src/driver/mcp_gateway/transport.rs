use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use serde_json::{Value, json};
use url::Url;
use vmux_profile::{Profile, ProfilePaths};

use crate::driver::mcp_proxy::McpProxy;
use crate::driver::proxy::ProxyTransport;
use crate::mcp_config::{McpAuthSpec, McpResolvedServer, McpServerSpec};

pub(super) struct StdioConnection {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for StdioConnection {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) enum ExternalConnection {
    Stdio(StdioConnection),
    Http {
        proxy: McpProxy,
        url: String,
        headers: BTreeMap<String, String>,
        header_env: BTreeMap<String, String>,
        bearer_env: Option<String>,
        auth: McpAuthSpec,
    },
    Sse {
        proxy: McpProxy,
        resource_url: String,
        endpoint: String,
        headers: BTreeMap<String, String>,
        header_env: BTreeMap<String, String>,
        bearer_env: Option<String>,
        auth: McpAuthSpec,
        receiver: mpsc::Receiver<Value>,
    },
}

impl ExternalConnection {
    const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);

    pub(super) fn connect(
        server: &McpResolvedServer,
        profile: &Profile,
        paths: &ProfilePaths,
        workspace_root: Option<PathBuf>,
        init_id: u64,
    ) -> Result<Self, String> {
        let mut connection = match &server.spec {
            McpServerSpec::Stdio {
                command,
                args,
                env,
                cwd,
                ..
            } => {
                let mut cmd = Command::new(command);
                cmd.args(args)
                    .envs(env)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                if let Some(dir) = Self::resolve_cwd(cwd.as_deref(), workspace_root.as_deref()) {
                    cmd.current_dir(dir);
                }
                let mut child = cmd.spawn().map_err(|error| {
                    format!("failed to spawn MCP server {}: {error}", server.id)
                })?;
                let stdin = child.stdin.take().ok_or("child stdin unavailable")?;
                let stdout = child.stdout.take().ok_or("child stdout unavailable")?;
                Self::Stdio(StdioConnection {
                    child,
                    stdin,
                    stdout: BufReader::new(stdout),
                })
            }
            McpServerSpec::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let proxy = McpProxy::new(
                    server.clone(),
                    profile.clone(),
                    paths.clone(),
                    workspace_root,
                )?;
                Self::Http {
                    proxy,
                    url: url.clone(),
                    headers: headers.clone(),
                    header_env: header_env.clone(),
                    bearer_env: bearer_token_env_var.clone(),
                    auth: auth.clone(),
                }
            }
            McpServerSpec::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let proxy = McpProxy::new(
                    server.clone(),
                    profile.clone(),
                    paths.clone(),
                    workspace_root,
                )?;
                let (endpoint, receiver) = Self::connect_sse(
                    &proxy,
                    url,
                    headers,
                    header_env,
                    bearer_token_env_var.as_deref(),
                    auth,
                )?;
                Self::Sse {
                    proxy,
                    resource_url: url.clone(),
                    endpoint,
                    headers: headers.clone(),
                    header_env: header_env.clone(),
                    bearer_env: bearer_token_env_var.clone(),
                    auth: auth.clone(),
                    receiver,
                }
            }
        };
        let _ = connection.send_rpc(
            init_id,
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {
                    "name": "vmux-mcp-gateway",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        )?;
        connection.send_notification("notifications/initialized", json!({}))?;
        Ok(connection)
    }

    pub(super) fn send_rpc(
        &mut self,
        id: u64,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let encoded = serde_json::to_string(&payload).map_err(|error| error.to_string())?;
        let response = match self {
            Self::Stdio(stdio) => {
                writeln!(stdio.stdin, "{encoded}").map_err(|error| error.to_string())?;
                stdio.stdin.flush().map_err(|error| error.to_string())?;
                let mut line = String::new();
                loop {
                    line.clear();
                    let read = stdio
                        .stdout
                        .read_line(&mut line)
                        .map_err(|error| error.to_string())?;
                    if read == 0 {
                        return Err("external MCP stdio server closed stdout".to_string());
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let Ok(frame) = serde_json::from_str::<Value>(trimmed) else {
                        continue;
                    };
                    if frame.get("id").and_then(Value::as_u64) == Some(id) {
                        break frame;
                    }
                }
            }
            Self::Http {
                proxy,
                url,
                headers,
                header_env,
                bearer_env,
                auth,
            } => {
                let frames = proxy.post_http(
                    url,
                    url,
                    headers,
                    header_env,
                    bearer_env.as_deref(),
                    auth,
                    &encoded,
                )?;
                frames
                    .into_iter()
                    .find(|frame| frame.get("id").and_then(Value::as_u64) == Some(id))
                    .ok_or_else(|| {
                        "external MCP HTTP server returned no matching response".to_string()
                    })?
            }
            Self::Sse {
                proxy,
                resource_url,
                endpoint,
                headers,
                header_env,
                bearer_env,
                auth,
                receiver,
            } => {
                let immediate = proxy.post_http(
                    endpoint,
                    resource_url,
                    headers,
                    header_env,
                    bearer_env.as_deref(),
                    auth,
                    &encoded,
                )?;
                if let Some(frame) = immediate
                    .into_iter()
                    .find(|frame| frame.get("id").and_then(Value::as_u64) == Some(id))
                {
                    frame
                } else {
                    let deadline = Instant::now() + Self::RESPONSE_TIMEOUT;
                    loop {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err("timed out waiting for MCP SSE response".to_string());
                        }
                        let frame = receiver
                            .recv_timeout(remaining)
                            .map_err(|_| "MCP SSE stream closed before responding".to_string())?;
                        if frame.get("id").and_then(Value::as_u64) == Some(id) {
                            break frame;
                        }
                    }
                }
            }
        };
        if let Some(error) = response.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string());
            return Err(message);
        }
        response
            .get("result")
            .cloned()
            .ok_or_else(|| "external MCP response missing result".to_string())
    }

    fn send_notification(&mut self, method: &str, params: Value) -> Result<(), String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let encoded = serde_json::to_string(&payload).map_err(|error| error.to_string())?;
        match self {
            Self::Stdio(stdio) => {
                writeln!(stdio.stdin, "{encoded}").map_err(|error| error.to_string())?;
                stdio.stdin.flush().map_err(|error| error.to_string())
            }
            Self::Http {
                proxy,
                url,
                headers,
                header_env,
                bearer_env,
                auth,
            } => {
                let _ = proxy.post_http(
                    url,
                    url,
                    headers,
                    header_env,
                    bearer_env.as_deref(),
                    auth,
                    &encoded,
                );
                Ok(())
            }
            Self::Sse {
                proxy,
                resource_url,
                endpoint,
                headers,
                header_env,
                bearer_env,
                auth,
                ..
            } => {
                let _ = proxy.post_http(
                    endpoint,
                    resource_url,
                    headers,
                    header_env,
                    bearer_env.as_deref(),
                    auth,
                    &encoded,
                );
                Ok(())
            }
        }
    }

    fn connect_sse(
        proxy: &McpProxy,
        url: &str,
        headers: &BTreeMap<String, String>,
        header_env: &BTreeMap<String, String>,
        bearer_env: Option<&str>,
        auth: &McpAuthSpec,
    ) -> Result<(String, mpsc::Receiver<Value>), String> {
        let is_oauth = matches!(auth, McpAuthSpec::OAuth { .. });
        let stream_client = Client::builder()
            .build()
            .map_err(|error| error.to_string())?;
        let response = proxy.open_sse_stream(
            &stream_client,
            url,
            headers,
            header_env,
            bearer_env,
            is_oauth,
            false,
        )?;
        let response = if response.status() == reqwest::StatusCode::UNAUTHORIZED && is_oauth {
            proxy.open_sse_stream(
                &stream_client,
                url,
                headers,
                header_env,
                bearer_env,
                true,
                true,
            )?
        } else {
            response
        };
        if !response.status().is_success() {
            return Err(format!("MCP SSE stream failed ({})", response.status()));
        }
        let base_url = Url::parse(url).map_err(|error| error.to_string())?;
        let mut sse_reader = BufReader::new(response);
        let endpoint = ProxyTransport::read_sse_endpoint(&mut sse_reader, &base_url)?;
        if endpoint.origin() != base_url.origin() {
            return Err("MCP SSE endpoint origin does not match server URL".to_string());
        }
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            ProxyTransport::pump_sse_channel(&mut sse_reader, &sender);
        });
        Ok((endpoint.to_string(), receiver))
    }

    fn resolve_cwd(cwd: Option<&str>, workspace_root: Option<&Path>) -> Option<PathBuf> {
        let raw = cwd?.trim();
        if raw.is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        if path.is_absolute() {
            Some(path)
        } else if let Some(root) = workspace_root {
            Some(root.join(path))
        } else {
            Some(path)
        }
    }
}
