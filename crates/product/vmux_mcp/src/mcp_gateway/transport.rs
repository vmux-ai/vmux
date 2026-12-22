use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::time::Duration;

use crossbeam_channel::{Receiver, bounded};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use url::Url;
use vmux_ecs::time::Clock;
use vmux_http::StatusCode;
use vmux_http::client::AsyncHttpClient;
use vmux_job::Job;
use vmux_job::process::{OwnedProcessGroup, OwnedProcessGroupIo};
use vmux_profile::{Profile, ProfilePaths};

use crate::mcp_config::{McpAuthSpec, McpResolvedServer, McpServerSpec};
use crate::mcp_proxy::McpProxy;
use crate::proxy::{JsonRpcIo, MAX_EVENT_BYTES, SseFramePump, SseStreamClient};

const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
const CHANNEL_BOUND: usize = 64;

struct ResponseWaiter {
    timeout: Duration,
}

impl ResponseWaiter {
    fn await_response(
        &self,
        receiver: &Receiver<Value>,
        id: u64,
        label: &str,
    ) -> Result<Value, String> {
        let clock = Clock::real();
        let deadline = clock.now() + self.timeout;
        loop {
            let remaining = deadline.saturating_duration_since(clock.now());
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
}

#[derive(Clone)]
struct SpawnStdioMcp {
    server_id: String,
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    cwd: Option<PathBuf>,
    runtime: tokio::runtime::Handle,
}

impl Job for SpawnStdioMcp {
    type Output = Result<StdioConnection, String>;

    fn run(self) -> Self::Output {
        let mut cmd = Command::new(&self.command);
        cmd.args(&self.args)
            .envs(&self.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = self.cwd {
            cmd.current_dir(dir);
        }
        let mut child = OwnedProcessGroup::spawn(&mut cmd)
            .map_err(|error| format!("failed to spawn MCP server {}: {error}", self.server_id))?;
        let stdin = OwnedProcessGroupIo::child_mut(&mut child)
            .stdin
            .take()
            .ok_or("child stdin unavailable")?;
        let child_stdout = OwnedProcessGroupIo::child_mut(&mut child)
            .stdout
            .take()
            .ok_or("child stdout unavailable")?;
        let (sender, receiver) = bounded::<Value>(CHANNEL_BOUND);
        self.runtime.spawn_blocking(move || {
            let io = JsonRpcIo {
                max_bytes: MAX_EVENT_BYTES,
            };
            let mut reader = BufReader::new(child_stdout);
            let mut line = String::new();
            loop {
                let Ok(read) = io.read_bounded_line(&mut reader, &mut line) else {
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
        Ok(StdioConnection {
            child,
            stdin,
            stdout: receiver,
        })
    }
}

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

impl StdioConnection {
    fn spawn(
        server_id: &str,
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&str>,
        workspace_root: Option<&PathBuf>,
        runtime: &tokio::runtime::Handle,
    ) -> Result<Self, String> {
        let resolved_cwd = cwd
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .map(PathBuf::from)
            .map(|path| match (workspace_root, path.is_absolute()) {
                (Some(root), false) => root.join(path),
                _ => path,
            });
        SpawnStdioMcp {
            server_id: server_id.to_string(),
            command: command.to_string(),
            args: args.to_vec(),
            env: env.clone(),
            cwd: resolved_cwd,
            runtime: runtime.clone(),
        }
        .run()
    }

    fn send_rpc(&mut self, id: u64, encoded: &str) -> Result<Value, String> {
        writeln!(self.stdin, "{encoded}").map_err(|error| error.to_string())?;
        self.stdin.flush().map_err(|error| error.to_string())?;
        ResponseWaiter {
            timeout: RESPONSE_TIMEOUT,
        }
        .await_response(&self.stdout, id, "external MCP stdio")
    }

    fn send_notification(&mut self, encoded: &str) -> Result<(), String> {
        writeln!(self.stdin, "{encoded}").map_err(|error| error.to_string())?;
        self.stdin.flush().map_err(|error| error.to_string())
    }
}

pub(super) struct HttpConnection {
    proxy: McpProxy,
    url: String,
    headers: BTreeMap<String, String>,
    header_env: BTreeMap<String, String>,
    bearer_env: Option<String>,
    auth: McpAuthSpec,
}

impl HttpConnection {
    fn from_spec(
        server: &McpResolvedServer,
        profile: &Profile,
        paths: &ProfilePaths,
        workspace_root: Option<PathBuf>,
    ) -> Result<Self, String> {
        let McpServerSpec::Http {
            url,
            headers,
            header_env,
            bearer_token_env_var,
            auth,
            ..
        } = &server.spec
        else {
            unreachable!();
        };
        Ok(Self {
            proxy: McpProxy::new(
                server.clone(),
                profile.clone(),
                paths.clone(),
                workspace_root,
            )?,
            url: url.clone(),
            headers: headers.clone(),
            header_env: header_env.clone(),
            bearer_env: bearer_token_env_var.clone(),
            auth: auth.clone(),
        })
    }

    fn send_rpc(&self, id: u64, encoded: &str) -> Result<Value, String> {
        let frames = self.proxy.relay().post_http(
            &self.url,
            &self.url,
            &self.headers,
            &self.header_env,
            self.bearer_env.as_deref(),
            &self.auth,
            encoded,
        )?;
        frames
            .into_iter()
            .find(|frame| frame.get("id").and_then(Value::as_u64) == Some(id))
            .ok_or_else(|| "external MCP HTTP server returned no matching response".to_string())
    }

    fn send_notification(&self, encoded: &str) -> Result<(), String> {
        self.proxy.relay().post_http(
            &self.url,
            &self.url,
            &self.headers,
            &self.header_env,
            self.bearer_env.as_deref(),
            &self.auth,
            encoded,
        )?;
        Ok(())
    }
}

struct SseConnector {
    proxy: McpProxy,
    url: String,
    headers: BTreeMap<String, String>,
    header_env: BTreeMap<String, String>,
    bearer_env: Option<String>,
    auth: McpAuthSpec,
    runtime: tokio::runtime::Handle,
}

impl SseConnector {
    fn open(self) -> Result<SseConnection, String> {
        let is_oauth = matches!(self.auth, McpAuthSpec::OAuth { .. });
        let client = AsyncHttpClient::new(Duration::from_secs(15))?;
        let sse = SseStreamClient {
            timeout: RESPONSE_TIMEOUT,
        };
        let relay = self.proxy.relay();
        let initial = relay.headers.build(
            &self.url,
            &self.headers,
            &self.header_env,
            self.bearer_env.as_deref(),
            is_oauth,
            false,
        )?;
        let mut response = sse.open(&self.runtime, &client, &self.url, &initial)?;
        if response.status() == StatusCode::UNAUTHORIZED && is_oauth {
            let refreshed = relay.headers.build(
                &self.url,
                &self.headers,
                &self.header_env,
                self.bearer_env.as_deref(),
                true,
                true,
            )?;
            response = sse.open(&self.runtime, &client, &self.url, &refreshed)?;
        }
        if !response.status().is_success() {
            return Err(format!("MCP SSE stream failed ({})", response.status()));
        }
        let base_url = Url::parse(&self.url).map_err(|error| error.to_string())?;
        let (endpoint, leftover) = sse.block_on(&self.runtime, async {
            tokio::time::timeout(
                RESPONSE_TIMEOUT,
                sse.read_endpoint(&mut response, &base_url),
            )
            .await
            .map_err(|_| "timed out waiting for MCP SSE endpoint event".to_string())?
        })?;
        if endpoint.origin() != base_url.origin() {
            return Err("MCP SSE endpoint origin does not match server URL".to_string());
        }
        let (sender, receiver) = bounded(CHANNEL_BOUND);
        let task = self.runtime.spawn(
            SseFramePump {
                max_bytes: MAX_EVENT_BYTES,
            }
            .pump(response, leftover, sender),
        );
        Ok(SseConnection {
            proxy: self.proxy,
            resource_url: self.url,
            endpoint: endpoint.to_string(),
            headers: self.headers,
            header_env: self.header_env,
            bearer_env: self.bearer_env,
            auth: self.auth,
            receiver,
            task,
        })
    }
}

pub(super) struct SseConnection {
    proxy: McpProxy,
    resource_url: String,
    endpoint: String,
    headers: BTreeMap<String, String>,
    header_env: BTreeMap<String, String>,
    bearer_env: Option<String>,
    auth: McpAuthSpec,
    receiver: Receiver<Value>,
    task: JoinHandle<()>,
}

impl Drop for SseConnection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl SseConnection {
    fn connect(
        server: &McpResolvedServer,
        profile: &Profile,
        paths: &ProfilePaths,
        workspace_root: Option<PathBuf>,
        runtime: &tokio::runtime::Handle,
    ) -> Result<Self, String> {
        let McpServerSpec::Sse {
            url,
            headers,
            header_env,
            bearer_token_env_var,
            auth,
            ..
        } = &server.spec
        else {
            unreachable!();
        };
        SseConnector {
            proxy: McpProxy::new(
                server.clone(),
                profile.clone(),
                paths.clone(),
                workspace_root,
            )?,
            url: url.clone(),
            headers: headers.clone(),
            header_env: header_env.clone(),
            bearer_env: bearer_token_env_var.clone(),
            auth: auth.clone(),
            runtime: runtime.clone(),
        }
        .open()
    }

    fn send_rpc(&self, id: u64, encoded: &str) -> Result<Value, String> {
        let immediate = self.proxy.relay().post_http(
            &self.endpoint,
            &self.resource_url,
            &self.headers,
            &self.header_env,
            self.bearer_env.as_deref(),
            &self.auth,
            encoded,
        )?;
        if let Some(frame) = immediate
            .into_iter()
            .find(|frame| frame.get("id").and_then(Value::as_u64) == Some(id))
        {
            Ok(frame)
        } else {
            ResponseWaiter {
                timeout: RESPONSE_TIMEOUT,
            }
            .await_response(&self.receiver, id, "MCP SSE")
        }
    }

    fn send_notification(&self, encoded: &str) -> Result<(), String> {
        self.proxy.relay().post_http(
            &self.endpoint,
            &self.resource_url,
            &self.headers,
            &self.header_env,
            self.bearer_env.as_deref(),
            &self.auth,
            encoded,
        )?;
        Ok(())
    }
}

pub(super) enum ExternalConnection {
    Stdio(StdioConnection),
    Http(HttpConnection),
    Sse(SseConnection),
}

impl ExternalConnection {
    pub(super) fn connect(
        server: &McpResolvedServer,
        profile: &Profile,
        paths: &ProfilePaths,
        workspace_root: Option<PathBuf>,
        init_id: u64,
        runtime: &tokio::runtime::Handle,
    ) -> Result<Self, String> {
        let mut connection = match &server.spec {
            McpServerSpec::Stdio {
                command,
                args,
                env,
                cwd,
                ..
            } => Self::Stdio(StdioConnection::spawn(
                &server.id,
                command,
                args,
                env,
                cwd.as_deref(),
                workspace_root.as_ref(),
                runtime,
            )?),
            McpServerSpec::Http { .. } => Self::Http(HttpConnection::from_spec(
                server,
                profile,
                paths,
                workspace_root,
            )?),
            McpServerSpec::Sse { .. } => Self::Sse(SseConnection::connect(
                server,
                profile,
                paths,
                workspace_root,
                runtime,
            )?),
        };
        let init = json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "vmux-mcp-gateway", "version": env!("CARGO_PKG_VERSION")}});
        let _ = connection.send_rpc(init_id, "initialize", init)?;
        let notif = serde_json::to_string(
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}),
        )
        .map_err(|error| error.to_string())?;
        match &mut connection {
            Self::Stdio(conn) => conn.send_notification(&notif)?,
            Self::Http(conn) => conn.send_notification(&notif)?,
            Self::Sse(conn) => conn.send_notification(&notif)?,
        }
        Ok(connection)
    }

    pub(super) fn send_rpc(
        &mut self,
        id: u64,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let encoded = serde_json::to_string(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .map_err(|error| error.to_string())?;
        let response = match self {
            Self::Stdio(conn) => conn.send_rpc(id, &encoded)?,
            Self::Http(conn) => conn.send_rpc(id, &encoded)?,
            Self::Sse(conn) => conn.send_rpc(id, &encoded)?,
        };
        if let Some(error) = response.get("error").filter(|error| !error.is_null()) {
            return Err(error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string()));
        }
        response
            .get("result")
            .cloned()
            .ok_or_else(|| "external MCP response missing result".to_string())
    }
}
