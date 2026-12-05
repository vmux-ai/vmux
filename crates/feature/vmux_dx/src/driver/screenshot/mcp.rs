use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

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

    pub(super) fn read_current(&mut self) -> Result<Value> {
        let text = self.call_tool("read_layout", json!({}))?;
        serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse read_layout snapshot: {error}").into())
    }

    pub(super) fn snapshot(&mut self) -> Result<Value> {
        let layout = self.read_current()?;
        self.saved_layout = Some(layout.clone());
        Ok(layout)
    }

    pub(super) fn apply(&mut self, layout: &Value) -> Result<Value> {
        let text = self.call_tool("update_layout", layout.clone())?;
        serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse update_layout response: {error}").into())
    }

    pub(super) fn focus_last_tab(&mut self, updated: &Value) -> Result<()> {
        let Some(target_id) = updated
            .get("tabs")
            .and_then(Value::as_array)
            .and_then(|tabs| tabs.last())
            .and_then(|tab| tab.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return Ok(());
        };
        for attempt in 0..4 {
            let current = self.read_current()?;
            if Self::is_tab_active(&current, &target_id) {
                return Ok(());
            }
            if attempt > 0 {
                thread::sleep(Duration::from_millis(1_200));
            }
            let Some(tabs) = current.get("tabs").and_then(Value::as_array) else {
                return Ok(());
            };
            let Some(target_idx) = tabs
                .iter()
                .position(|tab| tab.get("id").and_then(Value::as_str) == Some(target_id.as_str()))
            else {
                return Ok(());
            };
            let target_tab = &tabs[target_idx];
            let mut focused = serde_json::Map::new();
            focused.insert("tab".to_owned(), Value::String(target_id.clone()));
            if let Some((pane_id, stack_id)) = Self::first_pane_stack(&target_tab["root"]) {
                focused.insert("pane".to_owned(), Value::String(pane_id));
                if let Some(stack_id) = stack_id {
                    focused.insert("stack".to_owned(), Value::String(stack_id));
                }
            }
            let mut next = current.clone();
            if let Some(next_tabs) = next.get_mut("tabs").and_then(Value::as_array_mut) {
                for (idx, tab) in next_tabs.iter_mut().enumerate() {
                    if let Some(obj) = tab.as_object_mut() {
                        obj.insert("is_active".to_owned(), Value::Bool(idx == target_idx));
                    }
                }
            }
            if let Some(obj) = next.as_object_mut() {
                obj.insert("focused".to_owned(), Value::Object(focused));
            }
            let _ = self.apply(&next);
            thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    }

    fn is_tab_active(snapshot: &Value, tab_id: &str) -> bool {
        snapshot
            .get("tabs")
            .and_then(Value::as_array)
            .is_some_and(|tabs| {
                tabs.iter().any(|tab| {
                    tab.get("id").and_then(Value::as_str) == Some(tab_id)
                        && tab.get("is_active").and_then(Value::as_bool) == Some(true)
                })
            })
    }

    pub(super) fn wait_until_loaded(&mut self, timeout_ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            if let Ok(current) = self.read_current()
                && !Self::active_tab_loading(&current)
            {
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        let Some(original) = self.saved_layout.clone() else {
            return Ok(());
        };
        if self.apply(&original).is_ok() {
            self.saved_layout = None;
            return Ok(());
        }
        let mut current = self.read_current()?;
        let active_id = original
            .get("tabs")
            .and_then(Value::as_array)
            .and_then(|tabs| {
                tabs.iter()
                    .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
                    .and_then(|tab| tab.get("id"))
                    .and_then(Value::as_str)
            })
            .map(str::to_owned);
        if let Some(tabs) = current.get_mut("tabs").and_then(Value::as_array_mut) {
            for tab in tabs.iter_mut() {
                let id = tab.get("id").and_then(Value::as_str);
                let active = active_id.as_deref().is_some() && id == active_id.as_deref();
                if let Some(obj) = tab.as_object_mut() {
                    obj.insert("is_active".to_owned(), Value::Bool(active));
                }
            }
        }
        if let Some(focused) = original.get("focused").cloned()
            && let Some(obj) = current.as_object_mut()
        {
            obj.insert("focused".to_owned(), focused);
        }
        let _ = self.apply(&current)?;
        self.saved_layout = None;
        Ok(())
    }

    fn first_pane_stack(node: &Value) -> Option<(String, Option<String>)> {
        match node.get("kind").and_then(Value::as_str) {
            Some("pane") => {
                let pane_id = node.get("id").and_then(Value::as_str)?.to_owned();
                let stack_id = node
                    .get("stacks")
                    .and_then(Value::as_array)
                    .and_then(|stacks| stacks.first())
                    .and_then(|stack| stack.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                Some((pane_id, stack_id))
            }
            Some("split") => node
                .get("children")
                .and_then(Value::as_array)?
                .iter()
                .find_map(Self::first_pane_stack),
            _ => None,
        }
    }

    fn active_tab_loading(snapshot: &Value) -> bool {
        let Some(tabs) = snapshot.get("tabs").and_then(Value::as_array) else {
            return false;
        };
        let Some(active) = tabs
            .iter()
            .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .or_else(|| tabs.last())
        else {
            return false;
        };
        Self::node_loading(&active["root"])
    }

    fn node_loading(node: &Value) -> bool {
        match node.get("kind").and_then(Value::as_str) {
            Some("pane") => node
                .get("stacks")
                .and_then(Value::as_array)
                .is_some_and(|stacks| {
                    stacks
                        .iter()
                        .any(|stack| stack.get("is_loading").and_then(Value::as_bool) == Some(true))
                }),
            Some("split") => node
                .get("children")
                .and_then(Value::as_array)
                .is_some_and(|children| children.iter().any(Self::node_loading)),
            _ => false,
        }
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
