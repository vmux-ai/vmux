use std::error::Error;
use std::thread;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::Result;
use crate::demo::screenshot::StagedLayout;
use crate::demo::screenshot::preset::{CaptureTrigger, ConversationStage, DEFAULT_PROFILE};
use crate::demo::screenshot::stage::LayoutSnapshot;
use crate::demo::storage::screenshot_mcp::{McpClient, McpEnvironment, McpToolCall};

struct LayoutRestoreGuard {
    mcp: McpClient,
    saved_layout: Option<Value>,
    original_anchor_url: Option<String>,
}

impl Drop for LayoutRestoreGuard {
    fn drop(&mut self) {
        let Some(original) = self.saved_layout.take() else {
            return;
        };
        if let Some(url) = self.original_anchor_url.take() {
            let _ = McpToolCall {
                name: "browser_navigate",
                arguments: json!({ "url": url }),
            }
            .run(&mut self.mcp);
        }
        if let Err(error) = (McpToolCall {
            name: "update_layout",
            arguments: original,
        })
        .run(&mut self.mcp)
        {
            eprintln!("vmux dx screenshot: failed to restore original layout: {error}");
        }
    }
}

pub(super) struct ScreenshotSession {
    guard: LayoutRestoreGuard,
}

impl ScreenshotSession {
    pub(super) fn connect(profile: Option<&str>) -> Result<Self> {
        let mut session = Self {
            guard: LayoutRestoreGuard {
                mcp: McpClient::new(profile, DEFAULT_PROFILE)?,
                saved_layout: None,
                original_anchor_url: None,
            },
        };
        let snapshot = Value::try_from(&mut session)?;
        session.guard.original_anchor_url = LayoutSnapshot(&snapshot).anchor_url();
        session.guard.saved_layout = Some(snapshot);
        Ok(session)
    }

    pub(super) fn available_acp_agents(&self) -> Vec<String> {
        McpEnvironment::default().available_acp_agents()
    }

    pub(super) fn default_seed(&self) -> u64 {
        McpEnvironment::default().default_seed()
    }

    pub(super) fn stage_conversation(
        &mut self,
        stage: &ConversationStage,
        agent: &str,
    ) -> Result<String> {
        String::try_from(ConversationStageWire {
            stage,
            session: self,
            agent,
        })
    }

    pub(super) fn stage(&mut self, layout: &StagedLayout, timeout_ms: u64) -> Result<bool> {
        bool::try_from(LayoutStageRetry {
            session: self,
            layout,
            timeout_ms,
        })
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        let Some(original) = self.guard.saved_layout.clone() else {
            return Ok(());
        };
        if let Some(url) = self.guard.original_anchor_url.clone() {
            let _ = McpToolCall {
                name: "browser_navigate",
                arguments: json!({ "url": url }),
            }
            .run(&mut self.guard.mcp);
        }
        let _ = McpToolCall {
            name: "update_layout",
            arguments: original,
        }
        .run(&mut self.guard.mcp)?;
        self.guard.saved_layout = None;
        Ok(())
    }
}

impl TryFrom<&mut ScreenshotSession> for Value {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(session: &mut ScreenshotSession) -> Result<Self> {
        let text = McpToolCall {
            name: "read_layout",
            arguments: json!({}),
        }
        .run(&mut session.guard.mcp)?;
        serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse read_layout snapshot: {error}").into())
    }
}

struct ConversationStageWire<'a> {
    stage: &'a ConversationStage,
    session: &'a mut ScreenshotSession,
    agent: &'a str,
}

impl TryFrom<ConversationStageWire<'_>> for String {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(wire: ConversationStageWire<'_>) -> Result<Self> {
        let ConversationStageWire {
            stage,
            session,
            agent,
        } = wire;
        let mut arguments = json!({
            "prompt": stage.prompt,
            "agent": agent,
        });
        if let Some(cwd) = &stage.cwd
            && let Some(obj) = arguments.as_object_mut()
        {
            obj.insert("cwd".to_owned(), json!(cwd.display().to_string()));
        }
        let started_raw = McpToolCall {
            name: "start_session",
            arguments,
        }
        .run(&mut session.guard.mcp)?;
        let started: Value = serde_json::from_str(&started_raw)
            .map_err(|error| format!("Failed to parse start_session response: {error}"))?;
        let sid = started
            .get("sid")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or("start_session response is missing 'sid'")?;
        let deadline = SystemTime::now().checked_add(Duration::from_millis(stage.timeout_ms));
        while deadline.is_none_or(|deadline| SystemTime::now() < deadline) {
            let status_raw = McpToolCall {
                name: "session_status",
                arguments: json!({ "sid": sid }),
            }
            .run(&mut session.guard.mcp)?;
            let status: Value = serde_json::from_str(&status_raw)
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
            let ready = match stage.capture_on {
                CaptureTrigger::AwaitingApproval => state == "awaiting_approval",
                CaptureTrigger::Complete => state == "idle" && assistant_messages > 0,
            };
            if ready
                && (stage.capture_on == CaptureTrigger::AwaitingApproval
                    || !LayoutSnapshot(&Value::try_from(&mut *session)?).is_loading())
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
}

struct LayoutStageRetry<'a> {
    session: &'a mut ScreenshotSession,
    layout: &'a StagedLayout,
    timeout_ms: u64,
}

impl TryFrom<LayoutStageRetry<'_>> for bool {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(retry: LayoutStageRetry<'_>) -> Result<Self> {
        let LayoutStageRetry {
            session,
            layout,
            timeout_ms,
        } = retry;
        if let Some(url) = layout.navigate_url() {
            let _ = McpToolCall {
                name: "browser_navigate",
                arguments: json!({ "url": url }),
            }
            .run(&mut session.guard.mcp)?;
        }
        let mut last_error = None;
        let mut updated = false;
        for attempt in 0..4 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(800));
            }
            let current = Value::try_from(&mut *session)?;
            let staged = layout.build(&current)?;
            match (McpToolCall {
                name: "update_layout",
                arguments: staged,
            })
            .run(&mut session.guard.mcp)
            {
                Ok(_) => {
                    updated = true;
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        if !updated {
            return Err(last_error.unwrap_or_else(|| "Failed to stage screenshot layout".into()));
        }
        let deadline = SystemTime::now().checked_add(Duration::from_millis(timeout_ms));
        while deadline.is_none_or(|deadline| SystemTime::now() < deadline) {
            if !LayoutSnapshot(&Value::try_from(&mut *session)?).is_loading() {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(200));
        }
        Ok(false)
    }
}
