use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::task::{JoinHandle, block_in_place};
use tokio::time;
use url::Url;
use vmux_http::client::{AsyncHttpClient, AsyncHttpGet, AsyncHttpResponse};
use vmux_job::process::{OwnedProcessGroup, OwnedProcessGroupIo};
use vmux_path::BoundedRegular;
use vmux_tool::storage::{LegacyToolsMigration, MAX_CONFIG_READ_BYTES, Migrated};

use crate::mcp_config::{ResolvedServer, ResolvedWorkspaceRoot};

pub(crate) const MAX_EVENT_BYTES: usize = 2 * 1024 * 1024;

struct RelayChild(OwnedProcessGroup);

impl Drop for RelayChild {
    fn drop(&mut self) {
        let _ = OwnedProcessGroupIo::from(&mut self.0);
    }
}

#[derive(Clone)]
pub(crate) struct StdioRelay {
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) runtime: Handle,
}

impl TryFrom<StdioRelay> for () {
    type Error = String;

    fn try_from(relay: StdioRelay) -> Result<Self, Self::Error> {
        let mut cmd = crate::storage::LocalCommand::from(&relay.command).0;
        cmd.args(&relay.args)
            .envs(&relay.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(dir) = relay.cwd {
            cmd.current_dir(dir);
        }
        let mut child =
            RelayChild(OwnedProcessGroup::try_from(&mut cmd).map_err(|error| {
                format!("failed to spawn MCP server {}: {error}", relay.command)
            })?);
        let mut child_stdin = child
            .0
            .as_mut()
            .stdin
            .take()
            .ok_or("child stdin unavailable")?;
        let mut child_stdout = child
            .0
            .as_mut()
            .stdout
            .take()
            .ok_or("child stdout unavailable")?;
        let input_task = relay.runtime.spawn_blocking(move || {
            let mut stdin = io::stdin().lock();
            let _ = io::copy(&mut stdin, &mut child_stdin);
            let _ = child_stdin.flush();
        });
        let copy_result = {
            let mut stdout = io::stdout().lock();
            io::copy(&mut child_stdout, &mut stdout).and_then(|_| stdout.flush())
        };
        drop(child);
        drop(input_task);
        copy_result.map_err(|error| error.to_string())
    }
}

pub(crate) struct JsonRpcIo {
    pub(crate) max_bytes: usize,
}

pub(crate) struct BoundedLineCount(pub(crate) usize);

impl<R: BufRead + ?Sized> TryFrom<(&JsonRpcIo, &mut R, &mut String)> for BoundedLineCount {
    type Error = String;

    fn try_from(
        (io, reader, line): (&JsonRpcIo, &mut R, &mut String),
    ) -> Result<Self, Self::Error> {
        line.clear();
        let mut limited = Read::take(reader, (io.max_bytes as u64).saturating_add(1));
        let count = limited.read_line(line).map_err(|error| error.to_string())?;
        if count > io.max_bytes {
            return Err(format!(
                "MCP line exceeds maximum size of {} bytes",
                io.max_bytes
            ));
        }
        Ok(Self(count))
    }
}

pub(crate) struct JsonRpcWritten;

impl<W: Write + ?Sized> TryFrom<(&JsonRpcIo, &mut W, &Value)> for JsonRpcWritten {
    type Error = String;

    fn try_from((_io, writer, value): (&JsonRpcIo, &mut W, &Value)) -> Result<Self, Self::Error> {
        serde_json::to_writer(&mut *writer, value).map_err(|error| error.to_string())?;
        writer.write_all(b"\n").map_err(|error| error.to_string())?;
        writer.flush().map_err(|error| error.to_string())?;
        Ok(Self)
    }
}

impl<W: Write + ?Sized> TryFrom<(&JsonRpcIo, &mut W, Option<Value>, String)> for JsonRpcWritten {
    type Error = String;

    fn try_from(
        (io, writer, id, message): (&JsonRpcIo, &mut W, Option<Value>, String),
    ) -> Result<Self, Self::Error> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": {
                "code": -32000,
                "message": message,
            }
        });
        Self::try_from((io, writer, &payload))
    }
}

pub(crate) struct SseStreamClient {
    pub(crate) timeout: Duration,
}

pub(crate) struct OpenedSseStream(pub(crate) AsyncHttpResponse);

impl
    TryFrom<(
        &SseStreamClient,
        &Handle,
        &AsyncHttpClient,
        &str,
        &[(String, String)],
    )> for OpenedSseStream
{
    type Error = String;

    fn try_from(
        (client, runtime, stream_client, url, built): (
            &SseStreamClient,
            &Handle,
            &AsyncHttpClient,
            &str,
            &[(String, String)],
        ),
    ) -> Result<Self, Self::Error> {
        let mut headers = Vec::with_capacity(built.len() + 1);
        headers.push(("Accept".to_string(), "text/event-stream".to_string()));
        headers.extend(built.iter().cloned());
        let timeout = client.timeout;
        let future = async {
            time::timeout(
                timeout,
                AsyncHttpGet {
                    client: stream_client.clone(),
                    url: url.to_string(),
                    headers,
                },
            )
            .await
            .map_err(|_| "timed out waiting for MCP SSE response headers".to_string())?
            .map_err(|error| error.to_string())
        };
        let response = if Handle::try_current().is_ok() {
            block_in_place(|| runtime.block_on(future))
        } else {
            runtime.block_on(future)
        }?;
        Ok(Self(response))
    }
}

pub(crate) struct SseEndpointFrame(pub(crate) Url, pub(crate) Vec<u8>);

impl TryFrom<(&SseStreamClient, &Handle, &mut AsyncHttpResponse, &Url)> for SseEndpointFrame {
    type Error = String;

    fn try_from(
        (client, runtime, response, base_url): (
            &SseStreamClient,
            &Handle,
            &mut AsyncHttpResponse,
            &Url,
        ),
    ) -> Result<Self, Self::Error> {
        let timeout = client.timeout;
        let future = async {
            time::timeout(timeout, async {
                let mut buffer = Vec::new();
                let mut event = String::new();
                let mut data = String::new();
                let mut oversized = false;
                loop {
                    while let Some(newline) = buffer.iter().position(|byte| *byte == b'\n') {
                        let raw_line: Vec<u8> = buffer.drain(..=newline).collect();
                        let line = String::from_utf8_lossy(&raw_line);
                        let trimmed = line.trim_end_matches(['\r', '\n']);
                        if trimmed.is_empty() {
                            if oversized {
                                if event == "endpoint" {
                                    return Err(
                                        "MCP SSE endpoint event exceeded size limit".to_string()
                                    );
                                }
                                event.clear();
                                data.clear();
                                oversized = false;
                                continue;
                            }
                            if event == "endpoint" && !data.trim().is_empty() {
                                let endpoint = base_url
                                    .join(data.trim())
                                    .map_err(|error| format!("invalid SSE endpoint: {error}"))?;
                                return Ok(Self(endpoint, buffer));
                            }
                            event.clear();
                            data.clear();
                            continue;
                        }
                        if let Some(value) = trimmed.strip_prefix("event:") {
                            event = value.trim().to_string();
                        } else if let Some(value) = trimmed.strip_prefix("data:") {
                            if oversized {
                                continue;
                            }
                            let piece = value.trim();
                            if data.len().saturating_add(piece.len()) > MAX_EVENT_BYTES {
                                data.clear();
                                oversized = true;
                                continue;
                            }
                            if !data.is_empty() {
                                data.push('\n');
                            }
                            data.push_str(piece);
                        }
                    }
                    let Some(chunk) = (&mut *response).await.map_err(|error| error.to_string())?
                    else {
                        return Err(
                            "MCP SSE stream closed before sending endpoint event".to_string()
                        );
                    };
                    if buffer.len().saturating_add(chunk.len()) > MAX_EVENT_BYTES {
                        return Err("MCP SSE endpoint frame exceeded size limit".to_string());
                    }
                    buffer.extend_from_slice(&chunk);
                }
            })
            .await
            .map_err(|_| "timed out waiting for MCP SSE endpoint event".to_string())?
        };
        if Handle::try_current().is_ok() {
            block_in_place(|| runtime.block_on(future))
        } else {
            runtime.block_on(future)
        }
    }
}

pub(crate) struct SseFramePump {
    pub(crate) max_bytes: usize,
}

pub(crate) struct SsePumpTask(pub(crate) JoinHandle<()>);

impl
    From<(
        SseFramePump,
        &Handle,
        AsyncHttpResponse,
        Vec<u8>,
        SyncSender<Value>,
    )> for SsePumpTask
{
    fn from(
        (pump, runtime, mut response, mut buffer, sender): (
            SseFramePump,
            &Handle,
            AsyncHttpResponse,
            Vec<u8>,
            SyncSender<Value>,
        ),
    ) -> Self {
        let max_bytes = pump.max_bytes;
        Self(runtime.spawn(async move {
            let mut data = String::new();
            let mut oversized = false;
            loop {
                while let Some(newline) = buffer.iter().position(|byte| *byte == b'\n') {
                    let raw_line: Vec<u8> = buffer.drain(..=newline).collect();
                    let line = String::from_utf8_lossy(&raw_line);
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        if !oversized
                            && let Ok(mut value) = serde_json::from_str::<Value>(data.trim())
                            && value.get("id").is_some()
                        {
                            loop {
                                match sender.try_send(value) {
                                    Ok(()) => break,
                                    Err(TrySendError::Disconnected(_)) => return,
                                    Err(TrySendError::Full(returned)) => {
                                        value = returned;
                                        time::sleep(Duration::from_millis(5)).await;
                                    }
                                }
                            }
                        }
                        data.clear();
                        oversized = false;
                        continue;
                    }
                    if let Some(value) = trimmed.strip_prefix("data:") {
                        if oversized {
                            continue;
                        }
                        let piece = value.trim();
                        if data.len().saturating_add(piece.len()) > max_bytes {
                            data.clear();
                            oversized = true;
                            continue;
                        }
                        if !data.is_empty() {
                            data.push('\n');
                        }
                        data.push_str(piece);
                    }
                }
                let Ok(Some(chunk)) = (&mut response).await else {
                    return;
                };
                if buffer.len().saturating_add(chunk.len()) > max_bytes {
                    buffer.clear();
                    data.clear();
                    oversized = true;
                    continue;
                }
                buffer.extend_from_slice(&chunk);
            }
        }))
    }
}

pub(crate) struct SseFrames(pub(crate) Vec<Value>);

impl TryFrom<(&SseFramePump, &str)> for SseFrames {
    type Error = String;

    fn try_from((_pump, body): (&SseFramePump, &str)) -> Result<Self, Self::Error> {
        let mut frames = Vec::new();
        let mut data = String::new();
        for raw_line in body.lines() {
            let line = raw_line.trim_end_matches('\r');
            if line.is_empty() {
                if !data.trim().is_empty() {
                    let value: Value = serde_json::from_str(data.trim())
                        .map_err(|error| format!("invalid SSE JSON frame: {error}"))?;
                    frames.push(value);
                    data.clear();
                }
                continue;
            }
            if let Some(payload) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(payload.trim());
            }
        }
        if !data.trim().is_empty() {
            let value: Value = serde_json::from_str(data.trim())
                .map_err(|error| format!("invalid SSE JSON frame: {error}"))?;
            frames.push(value);
        }
        Ok(Self(frames))
    }
}

pub(crate) struct McpConfigLoader {
    pub(crate) config_dir: PathBuf,
    pub(crate) profile_dir: PathBuf,
    pub(crate) cwd: Option<PathBuf>,
}

pub(crate) struct ResolvedConfigServers(pub(crate) Vec<ResolvedServer>, pub(crate) Option<PathBuf>);

impl TryFrom<&McpConfigLoader> for ResolvedConfigServers {
    type Error = String;

    fn try_from(loader: &McpConfigLoader) -> Result<Self, Self::Error> {
        Migrated::try_from(&LegacyToolsMigration(&loader.config_dir))
            .map_err(|error| error.to_string())?;
        let workspace = loader
            .cwd
            .as_deref()
            .and_then(|cwd| ResolvedWorkspaceRoot::from(cwd).0);
        let mut input = crate::LayerInput::default();
        if let Ok(text) = String::try_from(BoundedRegular(
            (loader.config_dir.join("mcp.ron")).as_ref(),
            MAX_CONFIG_READ_BYTES,
        )) {
            input.global =
                crate::ConfigFile::try_from(text.as_str()).map_err(|error| error.to_string())?;
        }
        if loader.profile_dir != loader.config_dir
            && let Ok(text) = String::try_from(BoundedRegular(
                (loader.profile_dir.join("mcp.ron")).as_ref(),
                MAX_CONFIG_READ_BYTES,
            ))
        {
            input.profile =
                crate::ConfigFile::try_from(text.as_str()).map_err(|error| error.to_string())?;
        }
        if let Ok(text) = String::try_from(BoundedRegular(
            (loader.profile_dir.join("mcp-trust.ron")).as_ref(),
            MAX_CONFIG_READ_BYTES,
        )) {
            input.trust =
                crate::TrustStore::try_from(text.as_str()).map_err(|error| error.to_string())?;
        }
        let checkout_root = if let Some(workspace) = &workspace {
            input.repo_root = Some(workspace.primary_root.to_string_lossy().into_owned());
            if let Ok(text) = String::try_from(BoundedRegular(
                (workspace.checkout_root.join(".vmux/mcp.ron")).as_ref(),
                MAX_CONFIG_READ_BYTES,
            )) {
                input.project = crate::ConfigFile::try_from(text.as_str())
                    .map_err(|error| error.to_string())?;
            }
            if let Ok(text) = String::try_from(BoundedRegular(
                (workspace.primary_root.join(".vmux/mcp.local.ron")).as_ref(),
                MAX_CONFIG_READ_BYTES,
            )) {
                input.primary_local = crate::ConfigFile::try_from(text.as_str())
                    .map_err(|error| error.to_string())?;
            }
            if workspace.checkout_root != workspace.primary_root
                && let Ok(text) = String::try_from(BoundedRegular(
                    (workspace.checkout_root.join(".vmux/mcp.local.ron")).as_ref(),
                    MAX_CONFIG_READ_BYTES,
                ))
            {
                input.worktree_local = crate::ConfigFile::try_from(text.as_str())
                    .map_err(|error| error.to_string())?;
            }
            Some(workspace.checkout_root.clone())
        } else {
            None
        };
        Ok(Self(Vec::<ResolvedServer>::from(&input), checkout_root))
    }
}
