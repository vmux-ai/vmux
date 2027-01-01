use std::env;
use std::error::Error;
use std::ffi::OsString;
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

impl TryFrom<(Option<&str>, &str)> for McpClient {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((profile, fallback_profile): (Option<&str>, &str)) -> Result<Self> {
        let exe = env::current_exe()?;
        let resolved = profile
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                vmux_profile::Environment::from(())
                    .profile_raw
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
        let id = client.next_id;
        client.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "vmux-dx-screenshot", "version": "1" }
            },
        });
        writeln!(client.stdin, "{payload}")?;
        client.stdin.flush()?;
        let mut line = String::new();
        if client.stdout.read_line(&mut line)? == 0 {
            return Err(
                "vmux mcp closed stdout unexpectedly; ensure Vmux Desktop is running".into(),
            );
        }
        let response: Value = serde_json::from_str(&line)?;
        if let Some(error) = response.get("error") {
            return Err(format!("vmux mcp error: {error}").into());
        }
        Ok(client)
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) struct McpToolCall<'a> {
    pub(crate) client: &'a mut McpClient,
    pub(crate) name: &'a str,
    pub(crate) arguments: Value,
}

impl TryFrom<McpToolCall<'_>> for String {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        McpToolCall {
            client,
            name,
            arguments,
        }: McpToolCall<'_>,
    ) -> Result<Self> {
        let id = client.next_id;
        client.next_id += 1;
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        });
        writeln!(client.stdin, "{payload}")?;
        client.stdin.flush()?;
        let mut line = Self::new();
        if client.stdout.read_line(&mut line)? == 0 {
            return Err(
                "vmux mcp closed stdout unexpectedly; ensure Vmux Desktop is running".into(),
            );
        }
        let response: Value = serde_json::from_str(&line)?;
        if let Some(error) = response.get("error") {
            return Err(format!("vmux mcp error: {error}").into());
        }
        let result = response.get("result").cloned().unwrap_or(Value::Null);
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
}

pub(crate) struct McpEnvironment {
    candidates: &'static [&'static str],
}

impl Default for McpEnvironment {
    fn default() -> Self {
        Self {
            candidates: DEFAULT_ACP_CANDIDATES,
        }
    }
}

impl From<&McpEnvironment> for u64 {
    fn from(environment: &McpEnvironment) -> Self {
        let _ = environment.candidates.len();
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(1)
    }
}

impl From<&McpEnvironment> for Vec<String> {
    fn from(environment: &McpEnvironment) -> Self {
        let Some(paths) = Option::<OsString>::from(vmux_path::SystemPathEnv) else {
            return environment
                .candidates
                .iter()
                .map(|agent| (*agent).to_owned())
                .collect();
        };
        let dirs: Vec<_> = env::split_paths(&paths).collect();
        let mut found = Vec::new();
        for candidate in environment.candidates {
            if dirs.iter().any(|dir| dir.join(candidate).is_file()) {
                found.push((*candidate).to_owned());
            }
        }
        if found.is_empty() {
            return environment
                .candidates
                .iter()
                .map(|agent| (*agent).to_owned())
                .collect();
        }
        found
    }
}
