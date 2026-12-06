use std::env;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::Result;

const DEFAULT_ACP_CANDIDATES: &[&str] = &["claude", "codex", "gemini"];

pub(crate) struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl McpClient {
    pub(crate) fn connect(profile: Option<&str>, fallback_profile: &str) -> Result<Self> {
        let exe = env::current_exe()?;
        let resolved = profile
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                env::var("VMUX_PROFILE")
                    .ok()
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty())
            })
            .unwrap_or_else(|| fallback_profile.to_owned());
        let mut command = Command::new(exe);
        command
            .args(["mcp", "--full-tools"])
            .env("VMUX_PROFILE", resolved)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().ok_or("Failed to open vmux mcp stdin")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("Failed to open vmux mcp stdout")?;
        let mut client = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
        };
        let _ = client.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "vmux-dx-screenshot", "version": "1" }
            }),
        )?;
        Ok(client)
    }

    pub(crate) fn default_seed(&self) -> u64 {
        let _ = self.next_id;
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(1)
    }

    pub(crate) fn available_acp_agents(&self) -> Vec<String> {
        let _ = self.next_id;
        let Some(paths) = env::var_os("PATH") else {
            return DEFAULT_ACP_CANDIDATES
                .iter()
                .map(|agent| (*agent).to_owned())
                .collect();
        };
        let dirs: Vec<_> = env::split_paths(&paths).collect();
        let mut found = Vec::new();
        for candidate in DEFAULT_ACP_CANDIDATES {
            if dirs.iter().any(|dir| dir.join(candidate).is_file()) {
                found.push((*candidate).to_owned());
            }
        }
        if found.is_empty() {
            return DEFAULT_ACP_CANDIDATES
                .iter()
                .map(|agent| (*agent).to_owned())
                .collect();
        }
        found
    }

    pub(crate) fn call_tool(&mut self, name: &str, arguments: Value) -> Result<String> {
        let result = self.rpc(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )?;
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(format!("vmux mcp tool '{name}' failed: {text}").into());
        }
        Ok(text)
    }

    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        writeln!(self.stdin, "{payload}")?;
        self.stdin.flush()?;
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line)?;
        if read == 0 {
            return Err(
                "vmux mcp closed stdout unexpectedly; ensure Vmux Desktop is running".into(),
            );
        }
        let response: Value = serde_json::from_str(&line)?;
        if let Some(error) = response.get("error") {
            return Err(format!("vmux mcp error: {error}").into());
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
