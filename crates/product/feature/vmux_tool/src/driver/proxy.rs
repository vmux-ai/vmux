use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

use crossbeam_channel::Sender;
use serde_json::{Value, json};
use url::Url;

use crate::mcp_config::McpResolvedServer;

pub(crate) struct ProxyTransport;

impl ProxyTransport {
    pub(crate) fn blocking_handle() -> tokio::runtime::Handle {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            return handle;
        }
        static RUNTIME: OnceLock<vmux_ecs::TokioRuntime> = OnceLock::new();
        RUNTIME
            .get_or_init(vmux_ecs::TokioRuntime::new)
            .handle()
            .clone()
    }

    pub(crate) fn relay_stdio(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<PathBuf>,
    ) -> Result<(), String> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        let mut child = cmd
            .spawn()
            .map_err(|error| format!("failed to spawn MCP server {command}: {error}"))?;
        let mut child_stdin = child.stdin.take().ok_or("child stdin unavailable")?;
        let mut child_stdout = child.stdout.take().ok_or("child stdout unavailable")?;
        let input_task = Self::blocking_handle().spawn_blocking(move || {
            let mut stdin = std::io::stdin().lock();
            let _ = std::io::copy(&mut stdin, &mut child_stdin);
            let _ = child_stdin.flush();
        });
        let copy_result = {
            let mut stdout = std::io::stdout().lock();
            std::io::copy(&mut child_stdout, &mut stdout).and_then(|_| stdout.flush())
        };
        let _ = child.kill();
        let _ = child.wait();
        drop(input_task);
        copy_result.map_err(|error| error.to_string())
    }

    pub(crate) fn read_sse_endpoint(
        reader: &mut impl BufRead,
        base_url: &Url,
    ) -> Result<Url, String> {
        let mut event = String::new();
        let mut data = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            if reader
                .read_line(&mut line)
                .map_err(|error| error.to_string())?
                == 0
            {
                return Err("MCP SSE stream closed before sending endpoint event".to_string());
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                if event == "endpoint" && !data.trim().is_empty() {
                    return base_url
                        .join(data.trim())
                        .map_err(|error| format!("invalid SSE endpoint: {error}"));
                }
                event.clear();
                data.clear();
                continue;
            }
            if let Some(value) = trimmed.strip_prefix("event:") {
                event = value.trim().to_string();
            } else if let Some(value) = trimmed.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(value.trim());
            }
        }
    }

    pub(crate) fn pump_sse_messages<W: Write>(reader: &mut impl BufRead, sink: &Arc<Mutex<W>>) {
        let mut data = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            let Ok(count) = reader.read_line(&mut line) else {
                return;
            };
            if count == 0 {
                return;
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                if let Ok(value) = serde_json::from_str::<Value>(data.trim()) {
                    let Ok(mut out) = sink.lock() else {
                        return;
                    };
                    if Self::write_frame(&mut *out, &value).is_err() {
                        return;
                    }
                }
                data.clear();
                continue;
            }
            if let Some(value) = trimmed.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(value.trim());
            }
        }
    }

    pub(crate) fn pump_sse_channel(reader: &mut impl BufRead, sender: &Sender<Value>) {
        const MAX_EVENT_BYTES: usize = 2 * 1024 * 1024;
        let mut data = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            let Ok(count) = reader.read_line(&mut line) else {
                return;
            };
            if count == 0 {
                return;
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                if let Ok(value) = serde_json::from_str::<Value>(data.trim())
                    && value.get("id").is_some()
                    && sender.send(value).is_err()
                {
                    return;
                }
                data.clear();
                continue;
            }
            if let Some(value) = trimmed.strip_prefix("data:") {
                let piece = value.trim();
                if data.len().saturating_add(piece.len()) > MAX_EVENT_BYTES {
                    data.clear();
                    continue;
                }
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(piece);
            }
        }
    }

    pub(crate) fn parse_sse_frames(body: &str) -> Result<Vec<Value>, String> {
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

    pub(crate) fn write_frame(writer: &mut dyn Write, value: &Value) -> Result<(), String> {
        serde_json::to_writer(&mut *writer, value).map_err(|error| error.to_string())?;
        writer.write_all(b"\n").map_err(|error| error.to_string())?;
        writer.flush().map_err(|error| error.to_string())
    }

    pub(crate) fn write_error(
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
        Self::write_frame(writer, &payload)
    }

    pub(crate) fn resolve_servers(
        config_dir: &Path,
        profile_dir: &Path,
        cwd: Option<&Path>,
    ) -> Result<(Vec<McpResolvedServer>, Option<PathBuf>), String> {
        let workspace = cwd.and_then(crate::McpWorkspaceRoot::resolve);
        let mut input = crate::McpLayerInput::default();
        if let Ok(text) =
            crate::driver::fs::LocalFs::read_to_string(&config_dir.join("tools").join("tools.toml"))
            && let Ok(manifest) = toml::from_str::<crate::ToolsManifest>(&text)
        {
            input.legacy = crate::McpConfigFile::from_legacy(&manifest.mcp);
        }
        if let Ok(text) = crate::driver::fs::LocalFs::read_to_string(&config_dir.join("mcp.ron")) {
            input.global = crate::McpConfigFile::parse(&text)?;
        }
        if profile_dir != config_dir
            && let Ok(text) =
                crate::driver::fs::LocalFs::read_to_string(&profile_dir.join("mcp.ron"))
        {
            input.profile = crate::McpConfigFile::parse(&text)?;
        }
        if let Ok(text) =
            crate::driver::fs::LocalFs::read_to_string(&profile_dir.join("mcp-trust.ron"))
        {
            input.trust = crate::McpTrustStore::parse(&text)?;
        }
        let checkout_root = if let Some(workspace) = &workspace {
            input.repo_root = Some(workspace.primary_root.to_string_lossy().into_owned());
            if let Ok(text) = crate::driver::fs::LocalFs::read_to_string(
                &workspace.checkout_root.join(".vmux/mcp.ron"),
            ) {
                input.project = crate::McpConfigFile::parse(&text)?;
            }
            if let Ok(text) = crate::driver::fs::LocalFs::read_to_string(
                &workspace.primary_root.join(".vmux/mcp.local.ron"),
            ) {
                input.primary_local = crate::McpConfigFile::parse(&text)?;
            }
            if workspace.checkout_root != workspace.primary_root
                && let Ok(text) = crate::driver::fs::LocalFs::read_to_string(
                    &workspace.checkout_root.join(".vmux/mcp.local.ron"),
                )
            {
                input.worktree_local = crate::McpConfigFile::parse(&text)?;
            }
            Some(workspace.checkout_root.clone())
        } else {
            None
        };
        Ok((input.resolve(), checkout_root))
    }

    pub(crate) fn resolve_server(
        config_dir: &Path,
        profile_dir: &Path,
        cwd: Option<&Path>,
        server_id: &str,
    ) -> Result<(McpResolvedServer, Option<PathBuf>), String> {
        let (servers, checkout_root) = Self::resolve_servers(config_dir, profile_dir, cwd)?;
        let server = servers
            .into_iter()
            .find(|candidate| candidate.id == server_id)
            .ok_or_else(|| format!("MCP server not found: {server_id}"))?;
        Ok((server, checkout_root))
    }
}
