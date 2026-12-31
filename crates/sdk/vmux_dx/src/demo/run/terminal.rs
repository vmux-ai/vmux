use std::error::Error;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Result;

use super::session::{DemoSession, DemoToolCall};
use super::stage::StageLayout;

pub(crate) struct DemoTerminalRunner<'a> {
    pub session: &'a mut DemoSession,
    pub command: &'a str,
}

impl TryFrom<DemoTerminalRunner<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(runner: DemoTerminalRunner<'_>) -> Result<Self> {
        let DemoTerminalRunner { session, command } = runner;
        let mut found_term: Option<(Value, Option<String>, Value)> = None;
        for _ in 0..16 {
            if let Ok((false, txt)) =
                <(bool, String)>::try_from(DemoToolCall(session, "read_layout", json!({})))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(tabs) = snap.get("tabs").and_then(Value::as_array)
            {
                let active = tabs
                    .iter()
                    .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
                    .or_else(|| tabs.last());
                if let Some(root) = active.and_then(|tab| tab.get("root"))
                    && let Some((term_pane, pid)) =
                        Option::<(Value, Option<String>)>::from(StageLayout(root))
                {
                    let ready = pid.is_some();
                    found_term = Some((term_pane, pid, snap));
                    if ready {
                        break;
                    }
                }
            }
            thread::sleep(Duration::from_millis(400));
        }
        let Some((term_pane, pid, snap)) = found_term else {
            return Err("no terminal pane found in active tab".into());
        };
        let saved_focused = snap["focused"].clone();
        if pid.is_none()
            && let (Some(pid_str), Some(sid_str)) = (
                term_pane.get("id").and_then(Value::as_str),
                term_pane.pointer("/stacks/0/id").and_then(Value::as_str),
            )
        {
            let focused = json!({ "pane": pid_str, "stack": sid_str });
            let _ = <(bool, String)>::try_from(DemoToolCall(
                session,
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": focused }),
            ));
        }
        let _ = String::from(TerminalLineRunner {
            session,
            pid: pid.as_deref(),
            command: "",
            baseline: "",
        });
        let clear_text = "$env.PROMPT_COMMAND_RIGHT = {|| \"\" }; clear";
        let clear_args = match pid.as_deref() {
            Some(id) => json!({ "terminal": id, "text": clear_text, "enter": true }),
            None => json!({ "text": clear_text, "enter": true }),
        };
        let _ = <(bool, String)>::try_from(DemoToolCall(session, "terminal_send", clear_args));
        thread::sleep(Duration::from_millis(350));
        let baseline = String::from(TerminalLineRunner {
            session,
            pid: pid.as_deref(),
            command: "",
            baseline: "",
        });
        <()>::try_from(TerminalLineRunner {
            session,
            pid: pid.as_deref(),
            command,
            baseline: &baseline,
        })?;
        if pid.is_none() {
            thread::sleep(Duration::from_millis(1600));
            let _ = <(bool, String)>::try_from(DemoToolCall(
                session,
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": saved_focused }),
            ));
        }
        Ok(())
    }
}

struct TerminalLineRunner<'a> {
    session: &'a mut DemoSession,
    pid: Option<&'a str>,
    command: &'a str,
    baseline: &'a str,
}

impl From<TerminalLineRunner<'_>> for String {
    fn from(req: TerminalLineRunner<'_>) -> Self {
        let Some(id) = req.pid else {
            thread::sleep(Duration::from_millis(1200));
            return String::new();
        };
        let mut text = String::new();
        for _ in 0..16 {
            if let Ok((false, out)) = <(bool, String)>::try_from(DemoToolCall(
                req.session,
                "read_terminal",
                json!({ "terminal": id }),
            )) && !out.trim().is_empty()
            {
                text = out;
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        thread::sleep(Duration::from_millis(350));
        text
    }
}

impl TryFrom<TerminalLineRunner<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(req: TerminalLineRunner<'_>) -> Result<Self> {
        let mut baseline = req.baseline.to_owned();
        let lines: Vec<&str> = req
            .command
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        for (idx, line) in lines.iter().enumerate() {
            let args = match req.pid {
                Some(id) => json!({ "terminal": id, "text": line, "enter": true }),
                None => json!({ "text": line, "enter": true }),
            };
            let (serr, stxt) =
                <(bool, String)>::try_from(DemoToolCall(req.session, "terminal_send", args))?;
            if serr {
                return Err(format!("terminal_send failed: {stxt}").into());
            }
            if let Some(id) = req.pid {
                let baseline_trimmed = baseline.trim();
                let (mut prev, mut stable) = (String::new(), 0u8);
                for _ in 0..30 {
                    if let Ok((false, out)) = <(bool, String)>::try_from(DemoToolCall(
                        req.session,
                        "read_terminal",
                        json!({ "terminal": id }),
                    )) && out.trim() != baseline_trimmed
                        && out.lines().filter(|l| !l.trim().is_empty()).count() >= 2
                    {
                        stable = if out == prev { stable + 1 } else { 0 };
                        prev = out;
                        if stable >= 2 {
                            break;
                        }
                    }
                    thread::sleep(Duration::from_millis(400));
                }
                if idx + 1 < lines.len() {
                    baseline = String::from(TerminalLineRunner {
                        session: req.session,
                        pid: Some(id),
                        command: "",
                        baseline: "",
                    });
                }
            } else if idx + 1 < lines.len() {
                thread::sleep(Duration::from_millis(2500));
            }
        }
        Ok(())
    }
}
