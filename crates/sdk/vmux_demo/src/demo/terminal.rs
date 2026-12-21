use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Result;

use super::session::DemoSession;
use super::stage::StageLayout;

pub(crate) struct DemoTerminalRunner<'a> {
    pub session: &'a mut DemoSession,
    pub command: &'a str,
}

impl DemoTerminalRunner<'_> {
    pub(crate) fn run(&mut self) -> Result<()> {
        let command = self.command;
        let mut found_term: Option<(Value, Option<String>, Value)> = None;
        for _ in 0..16 {
            if let Ok((false, txt)) = self.session.call("read_layout", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(tabs) = snap.get("tabs").and_then(Value::as_array)
            {
                let active = tabs
                    .iter()
                    .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
                    .or_else(|| tabs.last());
                if let Some(root) = active.and_then(|tab| tab.get("root"))
                    && let Some((term_pane, pid)) = StageLayout(root).find_terminal()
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
            let _ = self.session.call(
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": focused }),
            );
        }
        let _ = self.wait_for_prompt(pid.as_deref());
        let _ = TerminalLineRunner(self).send(
            pid.as_deref(),
            "$env.PROMPT_COMMAND_RIGHT = {|| \"\" }; clear",
        );
        thread::sleep(Duration::from_millis(350));
        let baseline = self.wait_for_prompt(pid.as_deref());
        TerminalLineRunner(self).run_lines(pid.as_deref(), command, &baseline)?;
        if pid.is_none() {
            thread::sleep(Duration::from_millis(1600));
            let _ = self.session.call(
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": saved_focused }),
            );
        }
        Ok(())
    }

    fn wait_for_prompt(&mut self, pid: Option<&str>) -> String {
        let Some(id) = pid else {
            thread::sleep(Duration::from_millis(1200));
            return String::new();
        };
        let mut text = String::new();
        for _ in 0..16 {
            if let Ok((false, out)) = self
                .session
                .call("read_terminal", json!({ "terminal": id }))
                && !out.trim().is_empty()
            {
                text = out;
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        thread::sleep(Duration::from_millis(350));
        text
    }

    fn wait_for_output(&mut self, id: &str, baseline: &str) {
        let baseline_trimmed = baseline.trim();
        let (mut prev, mut stable) = (String::new(), 0u8);
        for _ in 0..30 {
            if let Ok((false, out)) = self
                .session
                .call("read_terminal", json!({ "terminal": id }))
                && out.trim() != baseline_trimmed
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
    }
}

struct TerminalLineRunner<'a, 'b>(&'a mut DemoTerminalRunner<'b>);

impl TerminalLineRunner<'_, '_> {
    fn send(&mut self, pid: Option<&str>, text: &str) -> Result<(bool, String)> {
        let args = match pid {
            Some(id) => json!({ "terminal": id, "text": text, "enter": true }),
            None => json!({ "text": text, "enter": true }),
        };
        self.0.session.call("terminal_send", args)
    }

    fn run_lines(
        &mut self,
        pid: Option<&str>,
        command: &str,
        initial_baseline: &str,
    ) -> Result<()> {
        let mut baseline = initial_baseline.to_owned();
        let lines: Vec<&str> = command
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        for (idx, line) in lines.iter().enumerate() {
            let (serr, stxt) = self.send(pid, line)?;
            if serr {
                return Err(format!("terminal_send failed: {stxt}").into());
            }
            if let Some(id) = pid {
                self.0.wait_for_output(id, &baseline);
                if idx + 1 < lines.len() {
                    baseline = self.0.wait_for_prompt(Some(id));
                }
            } else if idx + 1 < lines.len() {
                thread::sleep(Duration::from_millis(2500));
            }
        }
        Ok(())
    }
}
