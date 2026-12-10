use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use url::Url;
use vmux_job::process::{OwnedProcessGroup, OwnedProcessGroupIo};
use vmux_profile::{Profile, ProfilePaths};

use crate::driver::mcp_proxy::McpProxy;
use crate::driver::proxy::ProxyTransport;
use crate::mcp_config::{McpAuthSpec, McpResolvedServer, McpServerSpec};

pub(super) struct StdioConnection {
    child: OwnedProcessGroup,
    stdin: ChildStdin,
    stdout: Receiver<Value>,
}

impl Drop for StdioConnection {
    fn drop(&mut self) {
        OwnedProcessGroupIo::kill_and_reap(&mut self.child);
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
        receiver: Receiver<Value>,
        task: JoinHandle<()>,
    },
}

impl Drop for ExternalConnection {
    fn drop(&mut self) {
        if let Self::Sse { task, .. } = self {
            task.abort();
        }
    }
}

impl ExternalConnection {
    const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
    const CHANNEL_BOUND: usize = 64;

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
            } => Self::spawn_stdio(
                &server.id,
                command,
                args,
                env,
                cwd.as_deref(),
                workspace_root.as_deref(),
            )?,
            McpServerSpec::Http { .. } | McpServerSpec::Sse { .. } => {
                Self::connect_remote(server, profile, paths, workspace_root)?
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

    fn spawn_stdio(
        server_id: &str,
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&str>,
        workspace_root: Option<&Path>,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = Self::resolve_cwd(cwd, workspace_root) {
            cmd.current_dir(dir);
        }
        let mut child = OwnedProcessGroup::spawn(&mut cmd)
            .map_err(|error| format!("failed to spawn MCP server {server_id}: {error}"))?;
        let stdin = OwnedProcessGroupIo::child_mut(&mut child)
            .stdin
            .take()
            .ok_or("child stdin unavailable")?;
        let child_stdout = OwnedProcessGroupIo::child_mut(&mut child)
            .stdout
            .take()
            .ok_or("child stdout unavailable")?;
        let (sender, receiver) = bounded::<Value>(Self::CHANNEL_BOUND);
        ProxyTransport::blocking_handle().spawn_blocking(move || {
            let mut reader = BufReader::new(child_stdout);
            let mut line = String::new();
            loop {
                let Ok(read) = ProxyTransport::read_bounded_line(
                    &mut reader,
                    &mut line,
                    ProxyTransport::MAX_EVENT_BYTES,
                ) else {
                    return;
                };
                if read == 0 {
                    return;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(frame) = serde_json::from_str::<Value>(trimmed)
                    && frame.get("id").is_some()
                    && sender.send(frame).is_err()
                {
                    return;
                }
            }
        });
        Ok(Self::Stdio(StdioConnection {
            child,
            stdin,
            stdout: receiver,
        }))
    }

    fn connect_remote(
        server: &McpResolvedServer,
        profile: &Profile,
        paths: &ProfilePaths,
        workspace_root: Option<PathBuf>,
    ) -> Result<Self, String> {
        let proxy = McpProxy::new(
            server.clone(),
            profile.clone(),
            paths.clone(),
            workspace_root,
        )?;
        match &server.spec {
            McpServerSpec::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => Ok(Self::Http {
                proxy,
                url: url.clone(),
                headers: headers.clone(),
                header_env: header_env.clone(),
                bearer_env: bearer_token_env_var.clone(),
                auth: auth.clone(),
            }),
            McpServerSpec::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                ..
            } => {
                let (endpoint, receiver, task) = Self::connect_sse(
                    &proxy,
                    url,
                    headers,
                    header_env,
                    bearer_token_env_var.as_deref(),
                    auth,
                )?;
                Ok(Self::Sse {
                    proxy,
                    resource_url: url.clone(),
                    endpoint,
                    headers: headers.clone(),
                    header_env: header_env.clone(),
                    bearer_env: bearer_token_env_var.clone(),
                    auth: auth.clone(),
                    receiver,
                    task,
                })
            }
            McpServerSpec::Stdio { .. } => unreachable!(),
        }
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
            Self::Stdio(stdio) => Self::send_stdio_rpc(stdio, id, &encoded)?,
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
                ..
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
                    Self::await_channel_response(receiver, id, "MCP SSE")?
                }
            }
        };
        if let Some(error) = response.get("error").filter(|error| !error.is_null()) {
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

    fn send_stdio_rpc(
        stdio: &mut StdioConnection,
        id: u64,
        encoded: &str,
    ) -> Result<Value, String> {
        writeln!(stdio.stdin, "{encoded}").map_err(|error| error.to_string())?;
        stdio.stdin.flush().map_err(|error| error.to_string())?;
        Self::await_channel_response(&stdio.stdout, id, "external MCP stdio")
    }

    fn await_channel_response(
        receiver: &Receiver<Value>,
        id: u64,
        label: &str,
    ) -> Result<Value, String> {
        let deadline = Instant::now() + Self::RESPONSE_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("timed out waiting for {label} response"));
            }
            let frame = receiver
                .recv_timeout(remaining)
                .map_err(|_| format!("{label} stream closed or timed out before responding"))?;
            if frame.get("id").and_then(Value::as_u64) == Some(id) {
                return Ok(frame);
            }
        }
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
                proxy.post_http(
                    url,
                    url,
                    headers,
                    header_env,
                    bearer_env.as_deref(),
                    auth,
                    &encoded,
                )?;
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
                proxy.post_http(
                    endpoint,
                    resource_url,
                    headers,
                    header_env,
                    bearer_env.as_deref(),
                    auth,
                    &encoded,
                )?;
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
    ) -> Result<(String, Receiver<Value>, JoinHandle<()>), String> {
        let is_oauth = matches!(auth, McpAuthSpec::OAuth { .. });
        let stream_client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| error.to_string())?;
        let handle = ProxyTransport::blocking_handle();
        let initial_headers =
            proxy.build_headers(url, headers, header_env, bearer_env, is_oauth, false)?;
        let response = handle.block_on(async {
            tokio::time::timeout(
                Self::RESPONSE_TIMEOUT,
                Self::send_sse_request(&stream_client, url, &initial_headers),
            )
            .await
            .map_err(|_| "timed out waiting for MCP SSE response headers".to_string())?
        })?;
        let mut response = if response.status() == reqwest::StatusCode::UNAUTHORIZED && is_oauth {
            let refreshed =
                proxy.build_headers(url, headers, header_env, bearer_env, true, true)?;
            handle.block_on(async {
                tokio::time::timeout(
                    Self::RESPONSE_TIMEOUT,
                    Self::send_sse_request(&stream_client, url, &refreshed),
                )
                .await
                .map_err(|_| "timed out waiting for MCP SSE response headers".to_string())?
            })?
        } else {
            response
        };
        if !response.status().is_success() {
            return Err(format!("MCP SSE stream failed ({})", response.status()));
        }
        let base_url = Url::parse(url).map_err(|error| error.to_string())?;
        let (endpoint, leftover) = handle.block_on(async {
            tokio::time::timeout(
                Self::RESPONSE_TIMEOUT,
                ProxyTransport::read_sse_endpoint_async(&mut response, &base_url),
            )
            .await
            .map_err(|_| "timed out waiting for MCP SSE endpoint event".to_string())?
        })?;
        if endpoint.origin() != base_url.origin() {
            return Err("MCP SSE endpoint origin does not match server URL".to_string());
        }
        let (sender, receiver) = bounded(Self::CHANNEL_BOUND);
        let task = handle.spawn(ProxyTransport::pump_sse_response(
            response, leftover, sender,
        ));
        Ok((endpoint.to_string(), receiver, task))
    }

    async fn send_sse_request(
        client: &Client,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<reqwest::Response, String> {
        let mut request = client
            .get(url)
            .header(reqwest::header::ACCEPT, "text/event-stream");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        request.send().await.map_err(|error| error.to_string())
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
