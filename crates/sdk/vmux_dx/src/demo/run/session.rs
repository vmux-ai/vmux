use std::error::Error;
use std::io::{BufRead, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::Result;
use crate::demo::storage::mcp::McpWire;

use super::quality::{BLANK_DOMINANCE_THRESHOLD, BlankRatio, PngSurface};
use super::stage::{StageLayout, StageLayoutMut, StagePaneLookup};

struct DemoWireGuard(Option<McpWire>);

impl Drop for DemoWireGuard {
    fn drop(&mut self) {
        if let Some(mut wire) = self.0.take() {
            let _ = wire.0.kill();
            let _ = wire.0.wait();
        }
    }
}

pub(crate) struct DemoSession {
    wire: DemoWireGuard,
    pub(crate) settle_ms: Vec<u64>,
}

impl From<McpWire> for DemoSession {
    fn from(wire: McpWire) -> Self {
        Self {
            wire: DemoWireGuard(Some(wire)),
            settle_ms: Vec::new(),
        }
    }
}

pub(crate) struct DemoToolCall<'a>(pub &'a mut DemoSession, pub &'a str, pub Value);

impl TryFrom<DemoToolCall<'_>> for (bool, String) {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(DemoToolCall(session, name, arguments): DemoToolCall<'_>) -> Result<Self> {
        let wire = session.wire.0.as_mut().ok_or("demo mcp session closed")?;
        let id = wire.3;
        wire.3 += 1;
        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }))?;
        writeln!(wire.1, "{line}")?;
        wire.1.flush()?;
        let mut response = String::new();
        if wire.2.read_line(&mut response)? == 0 {
            return Err("vmux mcp closed stdout".into());
        }
        let resp: Value = serde_json::from_str(&response)?;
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
}

pub(crate) struct CheckedDemoToolCall<'a>(pub &'a mut DemoSession, pub &'a str, pub Value);

impl TryFrom<CheckedDemoToolCall<'_>> for String {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        CheckedDemoToolCall(session, name, arguments): CheckedDemoToolCall<'_>,
    ) -> Result<Self> {
        let (is_err, text) = <(bool, Self)>::try_from(DemoToolCall(session, name, arguments))?;
        if is_err {
            let preview: Self = text.chars().take(240).collect();
            return Err(format!("demo MCP tool '{name}' failed: {preview}").into());
        }
        Ok(text)
    }
}

pub(crate) struct DemoSettleWait<'a>(pub &'a mut DemoSession, pub f64);

impl From<DemoSettleWait<'_>> for Option<Value> {
    fn from(DemoSettleWait(session, timeout_sec): DemoSettleWait<'_>) -> Self {
        let timeout = Duration::try_from_secs_f64(timeout_sec.clamp(0.0, 3600.0))
            .unwrap_or(Duration::from_secs(60));
        let started = SystemTime::now();
        let deadline = started.checked_add(timeout);
        loop {
            let now = SystemTime::now();
            if deadline.is_some_and(|deadline| now >= deadline) {
                session
                    .settle_ms
                    .push(now.duration_since(started).unwrap_or_default().as_millis() as u64);
                return None;
            }
            if let Ok((false, text)) =
                <(bool, String)>::try_from(DemoToolCall(session, "read_layout", json!({})))
                && let Ok(snap) = serde_json::from_str::<Value>(&text)
                && let Some(tabs) = snap.get("tabs").and_then(Value::as_array)
            {
                let active = tabs
                    .iter()
                    .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
                    .or_else(|| tabs.last());
                if let Some(root) = active.and_then(|tab| tab.get("root"))
                    && !bool::from(StageLayout(root))
                {
                    session
                        .settle_ms
                        .push(now.duration_since(started).unwrap_or_default().as_millis() as u64);
                    return Some(snap);
                }
            }
            thread::sleep(Duration::from_millis(150));
        }
    }
}

pub(crate) struct DemoPageActions<'a> {
    pub session: &'a mut DemoSession,
    pub region: (f32, f32, f32, f32),
    pub timeout_sec: f64,
}

impl TryFrom<DemoPageActions<'_>> for (Vec<u8>, PngSurface) {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(actions: DemoPageActions<'_>) -> Result<Self> {
        let DemoPageActions {
            session,
            region,
            timeout_sec,
        } = actions;
        let timeout = Duration::try_from_secs_f64(timeout_sec.clamp(0.0, 3600.0))
            .unwrap_or(Duration::from_secs(60));
        let deadline = SystemTime::now().checked_add(timeout);
        let mut last_ratio = 1.0f32;
        while deadline.is_none_or(|deadline| SystemTime::now() < deadline) {
            let bytes: Result<Vec<u8>> = (|| {
                let wire = session.wire.0.as_mut().ok_or("demo mcp session closed")?;
                let id = wire.3;
                wire.3 += 1;
                let line = serde_json::to_string(&json!({
                    "jsonrpc": "2.0", "id": id, "method": "tools/call",
                    "params": { "name": "screenshot", "arguments": {} },
                }))?;
                writeln!(wire.1, "{line}")?;
                wire.1.flush()?;
                let mut response = String::new();
                if wire.2.read_line(&mut response)? == 0 {
                    return Err("vmux mcp closed stdout".into());
                }
                let resp: Value = serde_json::from_str(&response)?;
                let result = resp.get("result").ok_or("missing screenshot result")?;
                if result["isError"].as_bool().unwrap_or(false) {
                    return Err(format!("screenshot failed: {result}").into());
                }
                let items = result["content"]
                    .as_array()
                    .ok_or("screenshot missing content array")?;
                for item in items {
                    if item["type"].as_str() == Some("image")
                        && let Some(data) = item["data"].as_str()
                    {
                        return Ok(STANDARD.decode(data)?);
                    }
                }
                Err("screenshot returned no image content".into())
            })();
            if let Ok(bytes) = bytes
                && let Ok(surface) = PngSurface::try_from(bytes.as_slice())
            {
                last_ratio = BlankRatio::from((&surface, region)).0;
                if last_ratio < BLANK_DOMINANCE_THRESHOLD {
                    return Ok((bytes, surface));
                }
            }
            thread::sleep(Duration::from_millis(200));
        }
        Err(format!(
            "content pane remained blank ({:.0}% uniform) after {timeout_sec:.1}s",
            last_ratio * 100.0
        )
        .into())
    }
}

pub(crate) struct SinglePaneNav<'a> {
    pub session: &'a mut DemoSession,
    pub url: &'a str,
}

impl TryFrom<SinglePaneNav<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(nav: SinglePaneNav<'_>) -> Result<Self> {
        let SinglePaneNav { session, url } = nav;
        let navigated = if url.starts_with("file://") {
            false
        } else {
            let (nav_err, _) = <(bool, String)>::try_from(DemoToolCall(
                session,
                "browser_navigate",
                json!({ "url": url }),
            ))?;
            !nav_err
        };
        if !navigated {
            let (err, _) = <(bool, String)>::try_from(DemoToolCall(
                session,
                "open_in_new_stack",
                json!({ "url": url }),
            ))?;
            if err {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(450));
        } else {
            thread::sleep(Duration::from_millis(250));
        }
        let Ok((false, txt)) =
            <(bool, String)>::try_from(DemoToolCall(session, "read_layout", json!({})))
        else {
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
        let mut focused = snap["focused"].clone();
        let focused_pane = focused
            .get("pane")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(root) = tabs.get_mut(target_idx).and_then(|tab| tab.get_mut("root")) {
            let mut changed = false;
            if root.get("kind").and_then(Value::as_str) == Some("split")
                && let Some(pane) = focused_pane
                    .as_deref()
                    .and_then(|pid| Option::<Value>::from(StagePaneLookup(root, pid)))
            {
                *root = pane;
                changed = true;
            }
            if let Some(sid) =
                Option::<String>::from(StageLayoutMut(root, focused_pane.as_deref(), Some(url)))
                    .or_else(|| Option::<String>::from(StageLayoutMut(root, None, Some(url))))
            {
                if !sid.is_empty() {
                    focused["stack"] = json!(sid);
                }
                changed = true;
            }
            if changed {
                let _ = <(bool, String)>::try_from(DemoToolCall(
                    session,
                    "update_layout",
                    json!({ "tabs": tabs, "focused": focused }),
                ));
                thread::sleep(Duration::from_millis(250));
            }
        }
        Ok(())
    }
}

pub(crate) struct SettingsApplier<'a> {
    pub session: &'a mut DemoSession,
    pub pairs: &'a [(String, String)],
}

impl From<SettingsApplier<'_>> for usize {
    fn from(applier: SettingsApplier<'_>) -> Self {
        for (path, value) in applier.pairs {
            let _ = <(bool, String)>::try_from(DemoToolCall(
                applier.session,
                "update_settings",
                json!({ "path": path, "value": value }),
            ));
        }
        applier.pairs.len()
    }
}

pub(crate) struct SpaceRenamer<'a> {
    pub session: &'a mut DemoSession,
    pub name: Option<&'a str>,
}

impl From<SpaceRenamer<'_>> for bool {
    fn from(renamer: SpaceRenamer<'_>) -> Self {
        let Some(name) = renamer
            .name
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return false;
        };
        let Ok((false, txt)) =
            <(bool, String)>::try_from(DemoToolCall(renamer.session, "list_spaces", json!({})))
        else {
            return false;
        };
        let Ok(spaces) = serde_json::from_str::<Value>(&txt) else {
            return false;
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
            return false;
        };
        let _ = <(bool, String)>::try_from(DemoToolCall(
            renamer.session,
            "rename_space",
            json!({ "space_id": space_id, "name": name }),
        ));
        true
    }
}

pub(crate) struct DemoAgentTurn<'a> {
    pub session: &'a mut DemoSession,
    pub agent: &'a str,
    pub prompt: &'a str,
    pub cwd: Option<&'a Path>,
    pub max_wait_sec: f64,
}

impl TryFrom<DemoAgentTurn<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(turn: DemoAgentTurn<'_>) -> Result<Self> {
        let DemoAgentTurn {
            session,
            agent,
            prompt,
            cwd,
            max_wait_sec,
        } = turn;
        let mut args = json!({ "agent": agent, "prompt": prompt });
        if let Some(dir) = cwd {
            args["cwd"] = json!(dir.display().to_string());
        }
        let (err, txt) = <(bool, String)>::try_from(DemoToolCall(session, "start_session", args))?;
        if err {
            return Err(format!("start_session failed for {agent}: {txt}").into());
        }
        let parsed: Value = serde_json::from_str(&txt)?;
        let sid = parsed
            .get("sid")
            .and_then(Value::as_str)
            .ok_or("start_session missing sid")?;
        let timeout = Duration::try_from_secs_f64(max_wait_sec.clamp(0.0, 3600.0))
            .unwrap_or(Duration::from_secs(35));
        let now = SystemTime::now();
        let deadline = now.checked_add(timeout).unwrap_or(now);
        let mut last_status = String::new();
        while SystemTime::now() < deadline {
            if let Ok((false, stxt)) = <(bool, String)>::try_from(DemoToolCall(
                session,
                "session_status",
                json!({ "sid": sid }),
            )) && let Ok(status) = serde_json::from_str::<Value>(&stxt)
            {
                last_status = stxt;
                if let Some(error) = status.get("error").and_then(Value::as_str) {
                    return Err(format!("agent {agent} session error: {error}").into());
                }
                let replies = status
                    .get("assistant_messages")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let state = status.get("state").and_then(Value::as_str).unwrap_or("");
                if state == "awaiting_approval"
                    && let Some(call_id) = status.get("approval_call_id").and_then(Value::as_str)
                {
                    thread::sleep(Duration::from_millis(1200));
                    let _ = <(bool, String)>::try_from(DemoToolCall(
                        session,
                        "session_approve",
                        json!({ "sid": sid, "call_id": call_id, "decision": "allow_always" }),
                    ));
                }
                if replies > 0 && state == "idle" {
                    println!("  [agent] {agent} completed reply cleanly");
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(700));
        }
        Err(
            format!("agent {agent} did not reach idle within {max_wait_sec}s (last={last_status})")
                .into(),
        )
    }
}
