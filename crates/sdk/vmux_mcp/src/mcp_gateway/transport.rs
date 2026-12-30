use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::runtime::Handle;
use url::Url;
use vmux_ecs::AsyncTaskHandle;
use vmux_ecs::time::Clock;
use vmux_http::StatusCode;
use vmux_http::client::AsyncHttpClient;
use vmux_job::process::{OwnedProcessGroup, OwnedProcessGroupIo};
use vmux_profile::{Paths, Profile};

use crate::mcp_config::{AuthSpec, ResolvedServer, ServerSpec};
use crate::mcp_proxy::{
    BuiltProxyHeaders, HeaderBuildRequest, HttpRelayPost, Proxy, RelayResponseFrames,
};
use crate::proxy::{
    BoundedLineCount, JsonRpcIo, MAX_EVENT_BYTES, OpenedSseStream, SseEndpointFrame, SseFramePump,
    SsePumpTask, SseStreamClient,
};

const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
const CHANNEL_BOUND: usize = 64;

pub(super) struct RpcResponse(pub(super) Value);

struct NotificationSent;

struct ResponseWaiter {
    timeout: Duration,
}

impl TryFrom<(&ResponseWaiter, &Receiver<Value>, u64, &str)> for RpcResponse {
    type Error = String;

    fn try_from(
        (waiter, receiver, id, label): (&ResponseWaiter, &Receiver<Value>, u64, &str),
    ) -> Result<Self, Self::Error> {
        let clock = Clock::real();
        let deadline = clock.now() + waiter.timeout;
        loop {
            let remaining = deadline.saturating_duration_since(clock.now());
            if remaining.is_zero() {
                return Err(format!("timed out waiting for {label} response"));
            }
            let frame = receiver
                .recv_timeout(remaining)
                .map_err(|_| format!("{label} stream closed or timed out before responding"))?;
            if frame.get("id").and_then(Value::as_u64) == Some(id) {
                return Ok(Self(frame));
            }
        }
    }
}

pub(super) struct StdioConnection {
    _child: OwnedProcessGroup,
    stdin: ChildStdin,
    stdout: Receiver<Value>,
}

impl
    TryFrom<(
        &str,
        &str,
        &[String],
        &BTreeMap<String, String>,
        Option<&str>,
        Option<&PathBuf>,
        &Handle,
    )> for StdioConnection
{
    type Error = String;

    fn try_from(
        (server_id, command, args, env, cwd, workspace_root, runtime): (
            &str,
            &str,
            &[String],
            &BTreeMap<String, String>,
            Option<&str>,
            Option<&PathBuf>,
            &Handle,
        ),
    ) -> Result<Self, Self::Error> {
        let resolved_cwd = cwd
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .map(PathBuf::from)
            .map(|path| match (workspace_root, path.is_absolute()) {
                (Some(root), false) => root.join(path),
                _ => path,
            });
        let mut cmd = crate::storage::LocalCommand::from(command).0;
        cmd.args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = resolved_cwd {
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
        let (sender, receiver) = sync_channel::<Value>(CHANNEL_BOUND);
        runtime.spawn_blocking(move || {
            let io = JsonRpcIo {
                max_bytes: MAX_EVENT_BYTES,
            };
            let mut reader = BufReader::new(child_stdout);
            let mut line = String::new();
            loop {
                let Ok(BoundedLineCount(read)) =
                    BoundedLineCount::try_from((&io, &mut reader, &mut line))
                else {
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
        Ok(Self {
            _child: child,
            stdin,
            stdout: receiver,
        })
    }
}

impl TryFrom<(&mut StdioConnection, u64, &str)> for RpcResponse {
    type Error = String;

    fn try_from(
        (conn, id, encoded): (&mut StdioConnection, u64, &str),
    ) -> Result<Self, Self::Error> {
        writeln!(conn.stdin, "{encoded}").map_err(|error| error.to_string())?;
        conn.stdin.flush().map_err(|error| error.to_string())?;
        Self::try_from((
            &ResponseWaiter {
                timeout: RESPONSE_TIMEOUT,
            },
            &conn.stdout,
            id,
            "external MCP stdio",
        ))
    }
}

impl TryFrom<(&mut StdioConnection, &str)> for NotificationSent {
    type Error = String;

    fn try_from((conn, encoded): (&mut StdioConnection, &str)) -> Result<Self, Self::Error> {
        writeln!(conn.stdin, "{encoded}").map_err(|error| error.to_string())?;
        conn.stdin.flush().map_err(|error| error.to_string())?;
        Ok(Self)
    }
}

pub(super) struct HttpConnection {
    proxy: Proxy,
    url: String,
    headers: BTreeMap<String, String>,
    header_env: BTreeMap<String, String>,
    bearer_env: Option<String>,
    auth: AuthSpec,
}

impl TryFrom<(&ResolvedServer, &Profile, &Paths, Option<PathBuf>)> for HttpConnection {
    type Error = String;

    fn try_from(
        (server, profile, paths, workspace_root): (
            &ResolvedServer,
            &Profile,
            &Paths,
            Option<PathBuf>,
        ),
    ) -> Result<Self, Self::Error> {
        let ServerSpec::Http {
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
            proxy: Proxy::try_from((
                server.clone(),
                profile.clone(),
                paths.clone(),
                workspace_root,
            ))
            .map_err(|error| error.to_string())?,
            url: url.clone(),
            headers: headers.clone(),
            header_env: header_env.clone(),
            bearer_env: bearer_token_env_var.clone(),
            auth: auth.clone(),
        })
    }
}

impl TryFrom<(&HttpConnection, u64, &str)> for RpcResponse {
    type Error = String;

    fn try_from((conn, id, encoded): (&HttpConnection, u64, &str)) -> Result<Self, Self::Error> {
        let frames = RelayResponseFrames::try_from(HttpRelayPost {
            relay: &conn.proxy.relay,
            post_url: &conn.url,
            resource_url: &conn.url,
            headers: &conn.headers,
            header_env: &conn.header_env,
            bearer_env: conn.bearer_env.as_deref(),
            auth: &conn.auth,
            body: encoded,
        })?
        .0;
        frames
            .into_iter()
            .find(|frame| frame.get("id").and_then(Value::as_u64) == Some(id))
            .map(Self)
            .ok_or_else(|| "external MCP HTTP server returned no matching response".to_string())
    }
}

impl TryFrom<(&HttpConnection, &str)> for NotificationSent {
    type Error = String;

    fn try_from((conn, encoded): (&HttpConnection, &str)) -> Result<Self, Self::Error> {
        RelayResponseFrames::try_from(HttpRelayPost {
            relay: &conn.proxy.relay,
            post_url: &conn.url,
            resource_url: &conn.url,
            headers: &conn.headers,
            header_env: &conn.header_env,
            bearer_env: conn.bearer_env.as_deref(),
            auth: &conn.auth,
            body: encoded,
        })?;
        Ok(Self)
    }
}

pub(super) struct SseConnection {
    proxy: Proxy,
    resource_url: String,
    endpoint: String,
    headers: BTreeMap<String, String>,
    header_env: BTreeMap<String, String>,
    bearer_env: Option<String>,
    auth: AuthSpec,
    receiver: Receiver<Value>,
    _task: AsyncTaskHandle,
}

impl TryFrom<(&ResolvedServer, &Profile, &Paths, Option<PathBuf>, &Handle)> for SseConnection {
    type Error = String;

    fn try_from(
        (server, profile, paths, workspace_root, runtime): (
            &ResolvedServer,
            &Profile,
            &Paths,
            Option<PathBuf>,
            &Handle,
        ),
    ) -> Result<Self, Self::Error> {
        let ServerSpec::Sse {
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
        let proxy = Proxy::try_from((
            server.clone(),
            profile.clone(),
            paths.clone(),
            workspace_root,
        ))
        .map_err(|error| error.to_string())?;
        let is_oauth = matches!(auth, AuthSpec::OAuth { .. });
        let client = AsyncHttpClient::try_from(Duration::from_secs(15))
            .map_err(|error| error.to_string())?;
        let sse = SseStreamClient {
            timeout: RESPONSE_TIMEOUT,
        };
        let open = |refresh| {
            let built = BuiltProxyHeaders::try_from(&HeaderBuildRequest {
                builder: &proxy.relay.headers,
                url,
                headers,
                header_env,
                bearer_env: bearer_token_env_var.as_deref(),
                is_oauth,
                force_refresh: refresh,
            })?
            .0;
            OpenedSseStream::try_from((&sse, runtime, &client, url.as_str(), built.as_slice()))
                .map(|opened| opened.0)
        };
        let mut response = open(false)?;
        if response.status == StatusCode::UNAUTHORIZED && is_oauth {
            response = open(true)?;
        }
        if !response.status.is_success() {
            return Err(format!("MCP SSE stream failed ({})", response.status));
        }
        let base_url = Url::parse(url).map_err(|error| error.to_string())?;
        let SseEndpointFrame(endpoint, leftover) =
            SseEndpointFrame::try_from((&sse, runtime, &mut response, &base_url))?;
        if endpoint.origin() != base_url.origin() {
            return Err("MCP SSE endpoint origin does not match server URL".to_string());
        }
        let (sender, receiver) = sync_channel(CHANNEL_BOUND);
        let pump = SseFramePump {
            max_bytes: MAX_EVENT_BYTES,
        };
        let task = SsePumpTask::from((pump, runtime, response, leftover, sender)).0;
        Ok(Self {
            proxy,
            resource_url: url.clone(),
            endpoint: endpoint.to_string(),
            headers: headers.clone(),
            header_env: header_env.clone(),
            bearer_env: bearer_token_env_var.clone(),
            auth: auth.clone(),
            receiver,
            _task: AsyncTaskHandle::from(task),
        })
    }
}

impl TryFrom<(&SseConnection, u64, &str)> for RpcResponse {
    type Error = String;

    fn try_from((conn, id, encoded): (&SseConnection, u64, &str)) -> Result<Self, Self::Error> {
        let immediate = RelayResponseFrames::try_from(HttpRelayPost {
            relay: &conn.proxy.relay,
            post_url: &conn.endpoint,
            resource_url: &conn.resource_url,
            headers: &conn.headers,
            header_env: &conn.header_env,
            bearer_env: conn.bearer_env.as_deref(),
            auth: &conn.auth,
            body: encoded,
        })?
        .0;
        if let Some(frame) = immediate
            .into_iter()
            .find(|frame| frame.get("id").and_then(Value::as_u64) == Some(id))
        {
            Ok(Self(frame))
        } else {
            Self::try_from((
                &ResponseWaiter {
                    timeout: RESPONSE_TIMEOUT,
                },
                &conn.receiver,
                id,
                "MCP SSE",
            ))
        }
    }
}

impl TryFrom<(&SseConnection, &str)> for NotificationSent {
    type Error = String;

    fn try_from((conn, encoded): (&SseConnection, &str)) -> Result<Self, Self::Error> {
        RelayResponseFrames::try_from(HttpRelayPost {
            relay: &conn.proxy.relay,
            post_url: &conn.endpoint,
            resource_url: &conn.resource_url,
            headers: &conn.headers,
            header_env: &conn.header_env,
            bearer_env: conn.bearer_env.as_deref(),
            auth: &conn.auth,
            body: encoded,
        })?;
        Ok(Self)
    }
}

pub(super) enum ExternalConnection {
    Stdio(StdioConnection),
    Http(HttpConnection),
    Sse(SseConnection),
}

impl
    TryFrom<(
        &ResolvedServer,
        &Profile,
        &Paths,
        Option<PathBuf>,
        u64,
        &Handle,
    )> for ExternalConnection
{
    type Error = String;

    fn try_from(
        (server, profile, paths, workspace_root, init_id, runtime): (
            &ResolvedServer,
            &Profile,
            &Paths,
            Option<PathBuf>,
            u64,
            &Handle,
        ),
    ) -> Result<Self, Self::Error> {
        let mut connection = match &server.spec {
            ServerSpec::Stdio {
                command,
                args,
                env,
                cwd,
                ..
            } => Self::Stdio(StdioConnection::try_from((
                server.id.as_str(),
                command.as_str(),
                args.as_slice(),
                env,
                cwd.as_deref(),
                workspace_root.as_ref(),
                runtime,
            ))?),
            ServerSpec::Http { .. } => Self::Http(HttpConnection::try_from((
                server,
                profile,
                paths,
                workspace_root,
            ))?),
            ServerSpec::Sse { .. } => Self::Sse(SseConnection::try_from((
                server,
                profile,
                paths,
                workspace_root,
                runtime,
            ))?),
        };
        let init = json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "vmux-mcp-gateway", "version": env!("CARGO_PKG_VERSION")}});
        let _ = RpcResponse::try_from((&mut connection, init_id, "initialize", init))?;
        let notif = serde_json::to_string(
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}),
        )
        .map_err(|error| error.to_string())?;
        match &mut connection {
            Self::Stdio(conn) => NotificationSent::try_from((conn, notif.as_str()))?,
            Self::Http(conn) => NotificationSent::try_from((&*conn, notif.as_str()))?,
            Self::Sse(conn) => NotificationSent::try_from((&*conn, notif.as_str()))?,
        };
        Ok(connection)
    }
}

impl TryFrom<(&mut ExternalConnection, u64, &str, Value)> for RpcResponse {
    type Error = String;

    fn try_from(
        (connection, id, method, params): (&mut ExternalConnection, u64, &str, Value),
    ) -> Result<Self, Self::Error> {
        let encoded = serde_json::to_string(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .map_err(|error| error.to_string())?;
        let response = match connection {
            ExternalConnection::Stdio(conn) => Self::try_from((conn, id, encoded.as_str()))?.0,
            ExternalConnection::Http(conn) => Self::try_from((&*conn, id, encoded.as_str()))?.0,
            ExternalConnection::Sse(conn) => Self::try_from((&*conn, id, encoded.as_str()))?.0,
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
            .map(Self)
            .ok_or_else(|| "external MCP response missing result".to_string())
    }
}
