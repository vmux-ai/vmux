use std::collections::BTreeMap;
use std::future::Future;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use crossbeam_channel::{Sender, TrySendError};
use serde_json::{Value, json};
use url::Url;
use vmux_job::process::{OwnedProcessGroup, OwnedProcessGroupIo};

use crate::mcp_config::McpResolvedServer;

pub(crate) const MAX_EVENT_BYTES: usize = 2 * 1024 * 1024;

struct RelayChild(OwnedProcessGroup);

impl Drop for RelayChild {
    fn drop(&mut self) {
        OwnedProcessGroupIo::kill_and_reap(&mut self.0);
    }
}

#[derive(Clone)]
pub(crate) struct StdioRelay {
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) runtime: tokio::runtime::Handle,
}

impl StdioRelay {
    pub(crate) fn run(self) -> Result<(), String> {
        let mut cmd = crate::storage::LocalCommand::command(&self.command);
        cmd.args(&self.args)
            .envs(&self.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(dir) = self.cwd {
            cmd.current_dir(dir);
        }
        let mut child =
            RelayChild(OwnedProcessGroup::spawn(&mut cmd).map_err(|error| {
                format!("failed to spawn MCP server {}: {error}", self.command)
            })?);
        let mut child_stdin = OwnedProcessGroupIo::child_mut(&mut child.0)
            .stdin
            .take()
            .ok_or("child stdin unavailable")?;
        let mut child_stdout = OwnedProcessGroupIo::child_mut(&mut child.0)
            .stdout
            .take()
            .ok_or("child stdout unavailable")?;
        let input_task = self.runtime.spawn_blocking(move || {
            let mut stdin = std::io::stdin().lock();
            let _ = std::io::copy(&mut stdin, &mut child_stdin);
            let _ = child_stdin.flush();
        });
        let copy_result = {
            let mut stdout = std::io::stdout().lock();
            std::io::copy(&mut child_stdout, &mut stdout).and_then(|_| stdout.flush())
        };
        drop(child);
        drop(input_task);
        copy_result.map_err(|error| error.to_string())
    }
}

pub(crate) struct JsonRpcIo {
    pub(crate) max_bytes: usize,
}

impl JsonRpcIo {
    pub(crate) fn read_bounded_line(
        &self,
        reader: &mut (impl BufRead + ?Sized),
        line: &mut String,
    ) -> Result<usize, String> {
        line.clear();
        let mut limited = std::io::Read::take(reader, (self.max_bytes as u64).saturating_add(1));
        let count = limited.read_line(line).map_err(|error| error.to_string())?;
        if count > self.max_bytes {
            return Err(format!(
                "MCP line exceeds maximum size of {} bytes",
                self.max_bytes
            ));
        }
        Ok(count)
    }

    pub(crate) fn write_frame(&self, writer: &mut dyn Write, value: &Value) -> Result<(), String> {
        serde_json::to_writer(&mut *writer, value).map_err(|error| error.to_string())?;
        writer.write_all(b"\n").map_err(|error| error.to_string())?;
        writer.flush().map_err(|error| error.to_string())
    }

    pub(crate) fn write_error(
        &self,
        writer: &mut dyn Write,
        id: Option<Value>,
        message: String,
    ) -> Result<(), String> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id.unwrap_or(Value::Null),
            "error": {
                "code": -32000,
                "message": message,
            }
        });
        self.write_frame(writer, &payload)
    }
}

pub(crate) struct SseStreamClient {
    pub(crate) timeout: Duration,
}

impl SseStreamClient {
    pub(crate) fn block_on<F: Future>(
        &self,
        runtime: &tokio::runtime::Handle,
        future: F,
    ) -> F::Output {
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| runtime.block_on(future))
        } else {
            runtime.block_on(future)
        }
    }

    pub(crate) fn open(
        &self,
        runtime: &tokio::runtime::Handle,
        stream_client: &vmux_http::client::AsyncHttpClient,
        url: &str,
        built: &[(String, String)],
    ) -> Result<vmux_http::client::AsyncHttpResponse, String> {
        let mut headers = Vec::with_capacity(built.len() + 1);
        headers.push(("Accept".to_string(), "text/event-stream".to_string()));
        headers.extend(built.iter().cloned());
        let timeout = self.timeout;
        self.block_on(runtime, async {
            tokio::time::timeout(timeout, stream_client.get(url, &headers))
                .await
                .map_err(|_| "timed out waiting for MCP SSE response headers".to_string())?
                .map_err(|error| error.to_string())
        })
    }

    pub(crate) async fn read_endpoint(
        &self,
        response: &mut vmux_http::client::AsyncHttpResponse,
        base_url: &Url,
    ) -> Result<(Url, Vec<u8>), String> {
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
                            return Err("MCP SSE endpoint event exceeded size limit".to_string());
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
                        return Ok((endpoint, buffer));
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
            let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? else {
                return Err("MCP SSE stream closed before sending endpoint event".to_string());
            };
            if buffer.len().saturating_add(chunk.len()) > MAX_EVENT_BYTES {
                return Err("MCP SSE endpoint frame exceeded size limit".to_string());
            }
            buffer.extend_from_slice(&chunk);
        }
    }
}

pub(crate) struct SseFramePump {
    pub(crate) max_bytes: usize,
}

impl SseFramePump {
    pub(crate) async fn pump(
        self,
        mut response: vmux_http::client::AsyncHttpResponse,
        mut buffer: Vec<u8>,
        sender: Sender<Value>,
    ) {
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
                                    tokio::time::sleep(Duration::from_millis(5)).await;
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
                    if data.len().saturating_add(piece.len()) > self.max_bytes {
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
            let Ok(Some(chunk)) = response.chunk().await else {
                return;
            };
            if buffer.len().saturating_add(chunk.len()) > self.max_bytes {
                buffer.clear();
                data.clear();
                oversized = true;
                continue;
            }
            buffer.extend_from_slice(&chunk);
        }
    }

    pub(crate) fn parse_frames(&self, body: &str) -> Result<Vec<Value>, String> {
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
        Ok(frames)
    }
}

pub(crate) struct McpConfigLoader {
    pub(crate) config_dir: PathBuf,
    pub(crate) profile_dir: PathBuf,
    pub(crate) cwd: Option<PathBuf>,
}

impl McpConfigLoader {
    pub(crate) fn resolve_servers(
        &self,
    ) -> Result<(Vec<McpResolvedServer>, Option<PathBuf>), String> {
        vmux_tool::storage::LegacyToolsMigration(&self.config_dir)
            .migrate()
            .map_err(|error| error.to_string())?;
        let workspace = self
            .cwd
            .as_deref()
            .and_then(crate::McpWorkspaceRoot::resolve);
        let mut input = crate::McpLayerInput::default();
        if let Ok(text) = vmux_tool::io::LocalFs(&self.config_dir.join("mcp.ron")).read_to_string()
        {
            input.global = crate::McpConfigFile::parse(&text).map_err(|error| error.to_string())?;
        }
        if self.profile_dir != self.config_dir
            && let Ok(text) =
                vmux_tool::io::LocalFs(&self.profile_dir.join("mcp.ron")).read_to_string()
        {
            input.profile =
                crate::McpConfigFile::parse(&text).map_err(|error| error.to_string())?;
        }
        if let Ok(text) =
            vmux_tool::io::LocalFs(&self.profile_dir.join("mcp-trust.ron")).read_to_string()
        {
            input.trust = crate::McpTrustStore::parse(&text).map_err(|error| error.to_string())?;
        }
        let checkout_root = if let Some(workspace) = &workspace {
            input.repo_root = Some(workspace.primary_root.to_string_lossy().into_owned());
            if let Ok(text) = vmux_tool::io::LocalFs(&workspace.checkout_root.join(".vmux/mcp.ron"))
                .read_to_string()
            {
                input.project =
                    crate::McpConfigFile::parse(&text).map_err(|error| error.to_string())?;
            }
            if let Ok(text) =
                vmux_tool::io::LocalFs(&workspace.primary_root.join(".vmux/mcp.local.ron"))
                    .read_to_string()
            {
                input.primary_local =
                    crate::McpConfigFile::parse(&text).map_err(|error| error.to_string())?;
            }
            if workspace.checkout_root != workspace.primary_root
                && let Ok(text) =
                    vmux_tool::io::LocalFs(&workspace.checkout_root.join(".vmux/mcp.local.ron"))
                        .read_to_string()
            {
                input.worktree_local =
                    crate::McpConfigFile::parse(&text).map_err(|error| error.to_string())?;
            }
            Some(workspace.checkout_root.clone())
        } else {
            None
        };
        Ok((input.resolve(), checkout_root))
    }

    pub(crate) fn resolve_server(
        &self,
        server_id: &str,
    ) -> Result<(McpResolvedServer, Option<PathBuf>), String> {
        let (servers, checkout_root) = self.resolve_servers()?;
        let server = servers
            .into_iter()
            .find(|candidate| candidate.id == server_id)
            .ok_or_else(|| format!("MCP server not found: {server_id}"))?;
        Ok((server, checkout_root))
    }
}
