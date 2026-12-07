use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Result;
use crate::driver::screenshot::McpClient;
use crate::screenshot::StagedLayout;
use crate::screenshot::preset::{CaptureTrigger, ConversationStage, DEFAULT_PROFILE};
use crate::screenshot::stage::{anchor_url, is_loading};

pub(super) struct ScreenshotSession {
    mcp: McpClient,
    saved_layout: Option<Value>,
    original_anchor_url: Option<String>,
}

impl ScreenshotSession {
    pub(super) fn connect(profile: Option<&str>) -> Result<Self> {
        let mut session = Self {
            mcp: McpClient::connect(profile, DEFAULT_PROFILE)?,
            saved_layout: None,
            original_anchor_url: None,
        };
        let snapshot = session.read_layout()?;
        session.original_anchor_url = anchor_url(&snapshot);
        session.saved_layout = Some(snapshot);
        Ok(session)
    }

    pub(super) fn available_acp_agents(&self) -> Vec<String> {
        crate::driver::screenshot::McpTransport.available_acp_agents(&self.mcp)
    }

    pub(super) fn default_seed(&self) -> u64 {
        crate::driver::screenshot::McpTransport.default_seed(&self.mcp)
    }

    pub(super) fn stage_conversation(
        &mut self,
        stage: &ConversationStage,
        agent: &str,
    ) -> Result<String> {
        let sid = parse_started_sid(&crate::driver::screenshot::McpTransport.call_tool(
            &mut self.mcp,
            "start_session",
            conversation_args(stage, agent),
        )?)?;
        let deadline = Instant::now() + Duration::from_millis(stage.timeout_ms);
        while Instant::now() < deadline {
            let status_raw = crate::driver::screenshot::McpTransport.call_tool(
                &mut self.mcp,
                "session_status",
                json!({ "sid": sid }),
            )?;
            if conversation_ready(&sid, &status_raw, stage.capture_on)?
                && (stage.capture_on == CaptureTrigger::AwaitingApproval
                    || !is_loading(&self.read_layout()?))
            {
                return Ok(sid);
            }
            thread::sleep(Duration::from_millis(400));
        }
        Err(format!(
            "Timed out waiting for ACP session '{sid}' to reach {} after {}ms",
            stage.capture_on, stage.timeout_ms
        )
        .into())
    }

    pub(super) fn stage(&mut self, layout: &StagedLayout, timeout_ms: u64) -> Result<bool> {
        if let Some(url) = layout.navigate_url() {
            let _ = crate::driver::screenshot::McpTransport.call_tool(
                &mut self.mcp,
                "browser_navigate",
                json!({ "url": url }),
            )?;
        }
        stage_with_retries(self, layout)?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            if !is_loading(&self.read_layout()?) {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(200));
        }
        Ok(false)
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        let Some(original) = self.saved_layout.clone() else {
            return Ok(());
        };
        if let Some(url) = self.original_anchor_url.clone() {
            let _ = crate::driver::screenshot::McpTransport.call_tool(
                &mut self.mcp,
                "browser_navigate",
                json!({ "url": url }),
            );
        }
        let mcp = crate::driver::screenshot::McpTransport;
        let _ = mcp.call_tool(&mut self.mcp, "update_layout", original)?;
        self.saved_layout = None;
        Ok(())
    }

    fn read_layout(&mut self) -> Result<Value> {
        let mcp = crate::driver::screenshot::McpTransport;
        let text = mcp.call_tool(&mut self.mcp, "read_layout", json!({}))?;
        serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse read_layout snapshot: {error}").into())
    }
}

impl Drop for ScreenshotSession {
    fn drop(&mut self) {
        if let Err(error) = self.restore() {
            eprintln!("vmux dx screenshot: failed to restore original layout: {error}");
        }
    }
}

fn conversation_args(stage: &ConversationStage, agent: &str) -> Value {
    let mut arguments = json!({
        "prompt": stage.prompt,
        "agent": agent,
    });
    if let Some(cwd) = &stage.cwd
        && let Some(obj) = arguments.as_object_mut()
    {
        obj.insert("cwd".to_owned(), json!(cwd.display().to_string()));
    }
    arguments
}

fn parse_started_sid(raw: &str) -> Result<String> {
    let started: Value = serde_json::from_str(raw)
        .map_err(|error| format!("Failed to parse start_session response: {error}"))?;
    started
        .get("sid")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "start_session response is missing 'sid'".into())
}

fn conversation_ready(sid: &str, raw: &str, trigger: CaptureTrigger) -> Result<bool> {
    let status: Value = serde_json::from_str(raw)
        .map_err(|error| format!("Failed to parse session_status response: {error}"))?;
    let state = status
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if state == "error" {
        let message = status
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown session error");
        return Err(format!("ACP session '{sid}' failed: {message}").into());
    }
    let assistant_messages = status
        .get("assistant_messages")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Ok(match trigger {
        CaptureTrigger::AwaitingApproval => state == "awaiting_approval",
        CaptureTrigger::Complete => state == "idle" && assistant_messages > 0,
    })
}

fn stage_with_retries(session: &mut ScreenshotSession, layout: &StagedLayout) -> Result<()> {
    let mut last_error = None;
    for attempt in 0..4 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(800));
        }
        let current = session.read_layout()?;
        let staged = layout.build(&current)?;
        match crate::driver::screenshot::McpTransport.call_tool(
            &mut session.mcp,
            "update_layout",
            staged,
        ) {
            Ok(_) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| "Failed to stage screenshot layout".into()))
}
