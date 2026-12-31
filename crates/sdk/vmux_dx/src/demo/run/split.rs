use std::error::Error;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Result;

use super::quality::PngSurface;
use super::session::{DemoPageActions, DemoSession, DemoSettleWait, DemoToolCall};
use super::spec::StepSpec;
use super::stage::{LayoutBuilder, TabLayoutBuilder};
use super::terminal::DemoTerminalRunner;

pub(crate) struct DemoSplitRunner<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
    pub step: &'a StepSpec,
}

impl TryFrom<DemoSplitRunner<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(runner: DemoSplitRunner<'_>) -> Result<Self> {
        let step = runner.step;
        let has_web = step
            .panes
            .iter()
            .any(|p| p.url.starts_with("http://") || p.url.starts_with("https://"));
        let mut staged = false;
        for _ in 0..4 {
            if let Ok((false, txt)) =
                <(bool, String)>::try_from(DemoToolCall(runner.session, "read_layout", json!({})))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(payload) = Option::<Value>::from(&TabLayoutBuilder {
                    builder: runner.builder,
                    snap: &snap,
                    step,
                })
            {
                let (uerr, _) = <(bool, String)>::try_from(DemoToolCall(
                    runner.session,
                    "update_layout",
                    payload,
                ))?;
                if !uerr {
                    staged = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(600));
        }
        if !staged {
            return Err("stage_beside failed after retries".into());
        }
        if has_web {
            thread::sleep(Duration::from_millis(4500));
            let _ = Option::<Value>::from(DemoSettleWait(runner.session, 18.0));
            let _ = <(Vec<u8>, PngSurface)>::try_from(DemoPageActions {
                session: runner.session,
                region: (0.50, 0.14, 0.98, 0.56),
                timeout_sec: 14.0,
            })?;
        } else {
            thread::sleep(Duration::from_millis(1600));
            let _ = Option::<Value>::from(DemoSettleWait(runner.session, 12.0));
            let _ = <(Vec<u8>, PngSurface)>::try_from(DemoPageActions {
                session: runner.session,
                region: (0.50, 0.14, 0.98, 0.92),
                timeout_sec: 6.0,
            });
        }
        if let Some(cmd) = step.terminal_command.as_deref() {
            let formatted = cmd
                .replace("{repo}", &runner.builder.repo.display().to_string())
                .replace(
                    "{workspace}",
                    &runner.builder.workspace.display().to_string(),
                )
                .replace("{docker_sock}", runner.builder.docker_sock);
            <()>::try_from(DemoTerminalRunner {
                session: runner.session,
                command: &formatted,
            })?;
            thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    }
}
