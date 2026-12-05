use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

use crate::Result;

pub(super) struct McpLayoutSession {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    saved_layout: Option<Value>,
}

impl McpLayoutSession {
    pub(super) fn connect() -> Result<Self> {
        let exe = std::env::current_exe()?;
        let mut child = Command::new(exe)
            .args(["mcp", "--full-tools"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().ok_or("Failed to open vmux mcp stdin")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("Failed to open vmux mcp stdout")?;
        let mut session = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
            saved_layout: None,
        };
        let _ = session.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "vmux-dx-screenshot", "version": "1" }
            }),
        )?;
        Ok(session)
    }

    pub(super) fn saved_layout(&self) -> Option<&Value> {
        self.saved_layout.as_ref()
    }

    pub(super) fn snapshot(&mut self) -> Result<Value> {
        let text = self.call_tool("read_layout", json!({}))?;
        let layout: Value = serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse read_layout snapshot: {error}"))?;
        self.saved_layout = Some(layout.clone());
        Ok(layout)
    }

    pub(super) fn apply(&mut self, layout: &Value) -> Result<()> {
        let _ = self.call_tool("update_layout", layout.clone())?;
        Ok(())
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        if let Some(layout) = self.saved_layout.clone() {
            self.apply(&layout)?;
            self.saved_layout = None;
        }
        Ok(())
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

    fn call_tool(&mut self, name: &str, arguments: Value) -> Result<String> {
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
}

impl Drop for McpLayoutSession {
    fn drop(&mut self) {
        if let Err(error) = self.restore() {
            eprintln!("vmux dx screenshot: failed to restore original layout: {error}");
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
