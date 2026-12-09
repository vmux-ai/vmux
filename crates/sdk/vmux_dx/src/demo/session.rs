use std::io::{BufRead, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

use base64::Engine;
use serde_json::{Value, json};

use crate::Result;
use crate::driver::demo::mcp::{DemoMcp, McpWire};

use super::quality::PngSurface;
use super::spec::BookmarkSeed;
use super::stage::StageLayout;

pub(crate) struct DemoSession {
    wire: Option<McpWire>,
}

impl DemoSession {
    pub(crate) fn new(wire: McpWire) -> Self {
        Self { wire: Some(wire) }
    }

    pub(crate) fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        let wire = self.wire.as_mut().ok_or("demo mcp session closed")?;
        let id = wire.3;
        wire.3 += 1;
        let line = serde_json::to_string(
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        )?;
        writeln!(wire.1, "{line}")?;
        wire.1.flush()?;
        let mut response = String::new();
        if wire.2.read_line(&mut response)? == 0 {
            return Err("vmux mcp closed stdout".into());
        }
        Ok(serde_json::from_str(&response)?)
    }

    pub(crate) fn call(&mut self, name: &str, arguments: Value) -> Result<(bool, String)> {
        let resp = self.rpc(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )?;
        let result = resp.get("result").cloned().unwrap_or(Value::Null);
        let is_err = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut text = String::new();
        if let Some(items) = result.get("content").and_then(Value::as_array) {
            for item in items {
                if item.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(chunk) = item.get("text").and_then(Value::as_str)
                {
                    text.push_str(chunk);
                }
            }
        }
        if is_err && name != "read_layout" {
            let preview: String = text.chars().take(200).collect();
            eprintln!("  [warn] {name}: {preview}");
        }
        Ok((is_err, text))
    }

    pub(crate) fn wait_settled(&mut self, timeout_sec: f64) -> Option<Value> {
        let deadline = std::time::Instant::now() + Duration::from_secs_f64(timeout_sec);
        while std::time::Instant::now() < deadline {
            if let Ok((false, text)) = self.call("read_layout", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&text)
                && let Some(tabs) = snap.get("tabs").and_then(Value::as_array)
            {
                let active = tabs
                    .iter()
                    .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
                    .or_else(|| tabs.last());
                if let Some(root) = active.and_then(|tab| tab.get("root"))
                    && !StageLayout(root).is_loading()
                {
                    return Some(snap);
                }
            }
            thread::sleep(Duration::from_millis(400));
        }
        None
    }
}

impl Drop for DemoSession {
    fn drop(&mut self) {
        if let Some(wire) = self.wire.take() {
            DemoMcp::disconnect(wire);
        }
    }
}

pub(crate) struct DemoPageActions<'a> {
    pub session: &'a mut DemoSession,
}

impl DemoPageActions<'_> {
    pub(crate) fn screenshot_bytes(&mut self) -> Result<Vec<u8>> {
        let resp = self.session.rpc(
            "tools/call",
            json!({ "name": "screenshot", "arguments": {} }),
        )?;
        let result = resp.get("result").ok_or("missing screenshot result")?;
        if result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(format!("screenshot failed: {result}").into());
        }
        let items = result
            .get("content")
            .and_then(Value::as_array)
            .ok_or("screenshot missing content array")?;
        for item in items {
            if item.get("type").and_then(Value::as_str) == Some("image")
                && let Some(data) = item.get("data").and_then(Value::as_str)
            {
                return Ok(base64::engine::general_purpose::STANDARD.decode(data)?);
            }
        }
        Err("screenshot returned no image content".into())
    }

    pub(crate) fn seed_bookmarks(&mut self, bookmarks: &[BookmarkSeed]) {
        for bm in bookmarks {
            let tool = if bm.pinned {
                "bookmark_pin"
            } else {
                "bookmark_add"
            };
            let _ = self
                .session
                .call(tool, json!({ "url": bm.url, "title": bm.title }));
        }
    }

    pub(crate) fn wait_pane_painted(
        &mut self,
        region: (f32, f32, f32, f32),
        timeout_sec: f64,
    ) -> Result<()> {
        let deadline = std::time::Instant::now() + Duration::from_secs_f64(timeout_sec);
        let mut last_ratio = 1.0f32;
        while std::time::Instant::now() < deadline {
            if let Ok(bytes) = self.screenshot_bytes()
                && let Ok(surface) = PngSurface::decode(&bytes)
            {
                last_ratio = surface.blank_ratio(region);
                if !surface.is_blank_pane(region) {
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(600));
        }
        Err(format!(
            "content pane remained blank ({:.0}% uniform) after {timeout_sec:.1}s",
            last_ratio * 100.0
        )
        .into())
    }

    pub(crate) fn open_internal_url(&mut self, url: &str, kind: &str) -> Result<()> {
        let (err, _) = self
            .session
            .call("open_in_new_stack", json!({ "url": url }))?;
        if err {
            let _ = self
                .session
                .call("browser_navigate", json!({ "url": url }))?;
        }
        let _ = kind;
        Ok(())
    }
}

pub(crate) struct SinglePaneNav<'a>(pub &'a mut DemoSession);

impl SinglePaneNav<'_> {
    pub(crate) fn open_only(&mut self, url: &str) -> Result<()> {
        let (err, _) = self.0.call("open_in_new_stack", json!({ "url": url }))?;
        if err {
            let _ = self.0.call("browser_navigate", json!({ "url": url }))?;
            return Ok(());
        }
        let Ok((false, txt)) = self.0.call("read_layout", json!({})) else {
            return Ok(());
        };
        let Ok(snap) = serde_json::from_str::<Value>(&txt) else {
            return Ok(());
        };
        let mut tabs = snap
            .get("tabs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let target_idx = tabs
            .iter()
            .position(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .unwrap_or(0);
        if let Some(stacks) = tabs
            .get_mut(target_idx)
            .and_then(|tab| tab.pointer_mut("/root/stacks"))
            .and_then(Value::as_array_mut)
            && stacks.len() > 1
        {
            let keep = stacks
                .iter()
                .rfind(|s| s.get("is_active").and_then(Value::as_bool) == Some(true))
                .or_else(|| stacks.last())
                .cloned();
            if let Some(active_stack) = keep {
                *stacks = vec![active_stack];
                let _ = self.0.call(
                    "update_layout",
                    json!({ "tabs": tabs, "focused": snap["focused"] }),
                );
            }
        }
        Ok(())
    }
}

pub(crate) struct SpaceRenamer<'a>(pub &'a mut DemoSession);

impl SpaceRenamer<'_> {
    pub(crate) fn rename_active(&mut self, name: Option<&str>) {
        let Some(name) = name.map(str::trim).filter(|value| !value.is_empty()) else {
            return;
        };
        let Ok((false, txt)) = self.0.call("list_spaces", json!({})) else {
            return;
        };
        let Ok(spaces) = serde_json::from_str::<Value>(&txt) else {
            return;
        };
        let Some(space_id) = spaces
            .as_array()
            .and_then(|list| {
                list.iter()
                    .find(|item| item["is_active"].as_bool() == Some(true))
                    .or_else(|| list.first())
            })
            .and_then(|item| item["id"].as_str())
        else {
            return;
        };
        let _ = self.0.call(
            "rename_space",
            json!({ "space_id": space_id, "name": name }),
        );
    }
}

pub(crate) struct DemoAgentTurn<'a> {
    pub session: &'a mut DemoSession,
}

impl DemoAgentTurn<'_> {
    pub(crate) fn run(
        &mut self,
        agent: &str,
        prompt: &str,
        cwd: Option<&Path>,
        max_wait_sec: f64,
    ) -> Result<()> {
        let mut args = json!({ "agent": agent, "prompt": prompt });
        if let Some(dir) = cwd {
            args["cwd"] = json!(dir.display().to_string());
        }
        let (err, txt) = self.session.call("start_session", args)?;
        if err {
            return Err(format!("start_session failed for {agent}: {txt}").into());
        }
        let parsed: Value = serde_json::from_str(&txt)?;
        let sid = parsed
            .get("sid")
            .and_then(Value::as_str)
            .ok_or("start_session missing sid")?;
        let deadline = std::time::Instant::now() + Duration::from_secs_f64(max_wait_sec);
        let mut last_status = String::new();
        let mut got_reply = false;
        while std::time::Instant::now() < deadline {
            if let Ok((false, stxt)) = self.session.call("session_status", json!({ "sid": sid }))
                && let Ok(status) = serde_json::from_str::<Value>(&stxt)
            {
                last_status = stxt;
                if let Some(error) = status.get("error").and_then(Value::as_str) {
                    return Err(format!("agent {agent} session error: {error}").into());
                }
                let replies = status
                    .get("assistant_messages")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if replies > 0 {
                    got_reply = true;
                }
                let state = status.get("state").and_then(Value::as_str).unwrap_or("");
                if state == "awaiting_approval"
                    && let Some(call_id) = status.get("approval_call_id").and_then(Value::as_str)
                {
                    thread::sleep(Duration::from_millis(1200));
                    let _ = self.session.call(
                        "session_approve",
                        json!({ "sid": sid, "call_id": call_id, "decision": "allow_always" }),
                    );
                }
                if replies > 0 && state == "idle" {
                    println!("  [agent] {agent} completed reply cleanly");
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(700));
        }
        if got_reply {
            println!("  [agent] {agent} produced reply cleanly");
            return Ok(());
        }
        Err(format!("agent {agent} timed out after {max_wait_sec}s (last={last_status})").into())
    }
}
