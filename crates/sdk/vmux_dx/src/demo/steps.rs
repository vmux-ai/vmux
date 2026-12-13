use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Result;

use super::browser_actions::DemoBrowserActions;
use super::knowledge_actions::DemoKnowledgeActions;
use super::quality::{RawSegment, SegmentKind};
use super::session::{DemoAgentTurn, DemoPageActions, DemoSession, SinglePaneNav, SpaceRenamer};
use super::spec::{DemoSpec, PaneSpec, StepSpec};
use super::stage::{LayoutBuilder, StageLayout};
use super::telemetry::{SamplePhase, StepLatency};

pub(crate) struct DemoTerminalRunner<'a> {
    pub session: &'a mut DemoSession,
}

impl DemoTerminalRunner<'_> {
    pub(crate) fn run(&mut self, command: &str) -> Result<()> {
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
        let _ = super::batch::TerminalLineRunner(self).send(
            pid.as_deref(),
            "$env.PROMPT_COMMAND_RIGHT = {|| \"\" }; clear",
        );
        thread::sleep(Duration::from_millis(350));
        let baseline_lines = self.wait_for_prompt(pid.as_deref());
        super::batch::TerminalLineRunner(self).run_lines(
            pid.as_deref(),
            command,
            baseline_lines,
        )?;
        if pid.is_none() {
            thread::sleep(Duration::from_millis(1600));
            let _ = self.session.call(
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": saved_focused }),
            );
        }
        Ok(())
    }

    pub(super) fn wait_for_prompt(&mut self, pid: Option<&str>) -> usize {
        let Some(id) = pid else {
            thread::sleep(Duration::from_millis(1800));
            return 0;
        };
        let mut lines = 0;
        for _ in 0..20 {
            if let Ok((false, out)) = self
                .session
                .call("read_terminal", json!({ "terminal": id }))
                && !out.trim().is_empty()
            {
                lines = out.lines().count();
                break;
            }
            thread::sleep(Duration::from_millis(300));
        }
        thread::sleep(Duration::from_millis(500));
        lines
    }

    pub(super) fn wait_for_output(&mut self, id: &str, baseline_lines: usize) {
        let (mut prev, mut stable) = (String::new(), 0u8);
        for _ in 0..45 {
            if let Ok((false, out)) = self
                .session
                .call("read_terminal", json!({ "terminal": id }))
                && out.lines().filter(|l| !l.trim().is_empty()).count() >= 2
                && out.lines().count() != baseline_lines
            {
                stable = if out == prev { stable + 1 } else { 0 };
                prev = out;
                if stable >= 3 {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(500));
        }
    }
}

pub(crate) struct DemoSplitRunner<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
}

impl DemoSplitRunner<'_> {
    pub(crate) fn run(&mut self, step: &StepSpec, hold: Duration) -> Result<()> {
        let weights = (!step.weights.is_empty()).then_some(step.weights.as_slice());
        let col_weights =
            (!step.column_weights.is_empty()).then_some(step.column_weights.as_slice());
        let has_web = step
            .panes
            .iter()
            .any(|p| p.url.starts_with("http://") || p.url.starts_with("https://"));
        self.stage_beside(&step.panes, weights, col_weights, step.preserve_terminal)?;
        if has_web {
            thread::sleep(Duration::from_millis(2400));
            let _ = self.session.wait_settled(18.0);
            DemoPageActions {
                session: self.session,
            }
            .wait_pane_painted((0.50, 0.14, 0.98, 0.56), 14.0)?;
        } else {
            let _ = self.session.wait_settled(12.0);
            let _ = DemoPageActions {
                session: self.session,
            }
            .wait_pane_painted((0.50, 0.14, 0.98, 0.92), 6.0);
        }
        if let Some(cmd) = step.terminal_command.as_deref() {
            let formatted = self.builder.format_tpl(cmd);
            DemoTerminalRunner {
                session: self.session,
            }
            .run(&formatted)?;
        }
        thread::sleep(hold);
        Ok(())
    }

    fn stage_beside(
        &mut self,
        right_specs: &[PaneSpec],
        weights: Option<&[f64]>,
        col_weights: Option<&[f64]>,
        preserve_terminal: bool,
    ) -> Result<()> {
        for _ in 0..4 {
            if let Ok((false, txt)) = self.session.call("read_layout", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(payload) = self.builder.build_beside(
                    &snap,
                    right_specs,
                    weights,
                    col_weights,
                    preserve_terminal,
                )
            {
                let (uerr, _) = self.session.call("update_layout", payload)?;
                if !uerr {
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(600));
        }
        Err("stage_beside failed after retries".into())
    }
}

pub(crate) struct DemoNavRunner<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
    pub internal_scheme: &'a str,
}

impl DemoNavRunner<'_> {
    pub(crate) fn run_navigate(&mut self, step: &StepSpec, hold: Duration) -> Result<SegmentKind> {
        let url = self.builder.format_tpl(step.url.as_deref().unwrap_or(""));
        if url.starts_with(self.internal_scheme) {
            let kind = step.kind.as_deref().unwrap_or_else(|| {
                url.trim_start_matches(self.internal_scheme)
                    .split('/')
                    .next()
                    .unwrap_or("browser")
            });
            DemoPageActions {
                session: self.session,
            }
            .open_internal_url(&url, kind)?;
        } else {
            let (err, _) = self
                .session
                .call("browser_navigate", json!({ "url": url }))?;
            if err {
                SinglePaneNav(self.session).open_only(&url)?;
            }
        }
        let _ = self.session.wait_settled(14.0);
        if url.starts_with("http://") || url.starts_with("https://") {
            DemoPageActions {
                session: self.session,
            }
            .wait_pane_painted((0.20, 0.14, 0.98, 0.95), 14.0)?;
        }
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }

    pub(crate) fn run_open_file(&mut self, step: &StepSpec, hold: Duration) -> Result<SegmentKind> {
        let raw_path = step.path.as_deref().ok_or("open_file step requires path")?;
        let mut args = json!({ "path": self.builder.format_tpl(raw_path), "focus": true });
        if let Some(dir) = step.direction.as_deref() {
            args["direction"] = json!(dir);
        }
        let (err, txt) = self.session.call("open_file", args)?;
        if err {
            return Err(format!("open_file failed: {txt}").into());
        }
        let _ = self.session.wait_settled(10.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }

    pub(crate) fn run_create_space(
        &mut self,
        step: &StepSpec,
        hold: Duration,
    ) -> Result<SegmentKind> {
        thread::sleep(Duration::from_secs(1));
        let name = step.space_name.as_deref().unwrap_or("Workspace");
        self.session
            .call_checked("create_space", json!({ "name": name }))?;
        let _ = self.session.wait_settled(12.0);
        if let Some(url) = step.url.as_deref() {
            self.session.call_checked(
                "browser_navigate",
                json!({ "url": self.builder.format_tpl(url) }),
            )?;
            let _ = self.session.wait_settled(12.0);
        }
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }

    pub(crate) fn run_add_tab(&mut self, step: &StepSpec, hold: Duration) -> Result<SegmentKind> {
        if let Ok((false, txt)) = self.session.call("read_layout", json!({}))
            && let Ok(snap) = serde_json::from_str::<Value>(&txt)
            && let Some(payload) = self.builder.build_add_tab(&snap, step)
        {
            self.session.call_checked("update_layout", payload)?;
        }
        let _ = self.session.wait_settled(10.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }

    pub(crate) fn run_open_in_new_stack(
        &mut self,
        step: &StepSpec,
        hold: Duration,
    ) -> Result<SegmentKind> {
        let url = self.builder.format_tpl(step.url.as_deref().unwrap_or(""));
        self.session
            .call_checked("open_in_new_stack", json!({ "url": url }))?;
        let _ = self.session.wait_settled(12.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }
}

pub(crate) struct DemoStepExecutor<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
    pub internal_scheme: &'a str,
}

impl DemoStepExecutor<'_> {
    pub(crate) fn execute(&mut self, demo: &DemoSpec, step: &StepSpec) -> Result<SegmentKind> {
        let hold = SamplePhase::hold_duration(step.hold_sec);
        match step.action.as_str() {
            "hold" => {
                thread::sleep(hold);
                Ok(SegmentKind::Hold)
            }
            "navigate" => DemoNavRunner {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .run_navigate(step, hold),
            "open_file" => DemoNavRunner {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .run_open_file(step, hold),
            "wait_visual_ready" => {
                DemoPageActions {
                    session: self.session,
                }
                .wait_pane_painted((0.20, 0.14, 0.98, 0.95), 14.0)?;
                thread::sleep(hold);
                Ok(SegmentKind::Hold)
            }
            "create_space" => DemoNavRunner {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .run_create_space(step, hold),
            "add_tab" => DemoNavRunner {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .run_add_tab(step, hold),
            "open_in_new_stack" => DemoNavRunner {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .run_open_in_new_stack(step, hold),
            "start_session" => DemoSessionStarter {
                session: self.session,
                builder: self.builder,
            }
            .run(demo, step, hold),
            "split_beside" => {
                DemoSplitRunner {
                    session: self.session,
                    builder: self.builder,
                }
                .run(step, hold)?;
                Ok(SegmentKind::Action)
            }
            "browser_fill" | "browser_click" | "browser_scroll" | "browser_key" => {
                DemoBrowserActions {
                    session: self.session,
                }
                .run(step, hold)
            }
            "verify_state" => {
                let _ = self.session.wait_settled(10.0);
                thread::sleep(hold);
                Ok(SegmentKind::Hold)
            }
            "write_knowledge" | "patch_knowledge" => DemoKnowledgeActions {
                session: self.session,
            }
            .run(step, hold),
            other => Err(format!("unknown demo step action '{other}'").into()),
        }
    }
}

struct DemoSessionStarter<'a> {
    session: &'a mut DemoSession,
    builder: &'a LayoutBuilder<'a>,
}

impl DemoSessionStarter<'_> {
    fn run(&mut self, demo: &DemoSpec, step: &StepSpec, hold: Duration) -> Result<SegmentKind> {
        let agent = step
            .agent
            .as_deref()
            .or(demo.agent.as_deref())
            .ok_or("start_session requires demo.agent or step.agent")?;
        let prompt = step
            .prompt
            .as_deref()
            .ok_or("start_session requires prompt")?;
        let fallback_cwd = self.builder.workspace.as_path();
        let cwd = if demo.use_repo_cwd {
            self.builder.repo
        } else {
            fallback_cwd
        };
        let max_wait = if step.max_wait_sec > 0.0 {
            step.max_wait_sec
        } else {
            35.0
        };
        DemoAgentTurn {
            session: self.session,
        }
        .run(agent, prompt, Some(cwd), max_wait)?;
        thread::sleep(hold);
        Ok(SegmentKind::Thinking)
    }
}

pub(crate) struct DemoRecorder<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
    pub internal_scheme: &'a str,
}

impl DemoRecorder<'_> {
    pub(crate) fn record(
        &mut self,
        demo: &DemoSpec,
        raw_dir: &Path,
        sampler: &mut dyn FnMut(SamplePhase),
    ) -> Result<(Vec<f64>, Vec<RawSegment>, Vec<StepLatency>)> {
        if self.session.wait_settled(24.0).is_none() {
            return Err(format!("[{}] desktop never became ready", demo.slug).into());
        }
        let _ = self.session.take_settle_samples();
        SpaceRenamer(self.session).rename_active(demo.space_name.as_deref());
        DemoPageActions {
            session: self.session,
        }
        .seed_bookmarks(&demo.bookmarks);
        SamplePhase::Setup.sleep_sampled(Duration::from_secs(1), sampler);
        let (rerr, rtxt) = self.session.call(
            "record_start",
            json!({ "max_secs": 240, "show_cursor": false }),
        )?;
        if rerr {
            return Err(format!("[{}] record_start failed: {rtxt}", demo.slug).into());
        }
        let t0 = Instant::now();
        let (mut marks, mut segments, mut latencies) = (vec![0.0], Vec::new(), Vec::new());
        SamplePhase::Idle.sleep_sampled(Duration::from_secs(1), sampler);
        for step in &demo.steps {
            let seg_start = t0.elapsed().as_secs_f64();
            if step.mark {
                marks.push(seg_start.max(0.1));
            }
            let kind = self.run_step(demo, step, sampler)?;
            let seg_end = t0.elapsed().as_secs_f64();
            latencies.push(StepLatency {
                action: step.action.clone(),
                duration_ms: ((seg_end - seg_start).max(0.0) * 1000.0).round() as u64,
                settle_ms: self.session.take_settle_samples(),
            });
            segments.push(RawSegment {
                start_sec: seg_start,
                end_sec: seg_end,
                kind,
            });
        }
        SamplePhase::Idle.sleep_sampled(Duration::from_millis(1500), sampler);
        let (serr, stxt) = self.session.call(
            "record_stop",
            json!({ "dir": raw_dir.display().to_string(), "name": demo.slug }),
        )?;
        if serr {
            return Err(format!("[{}] record_stop failed: {stxt}", demo.slug).into());
        }
        sampler(SamplePhase::Teardown);
        thread::sleep(Duration::from_millis(500));
        Ok((marks, segments, latencies))
    }

    fn run_step(
        &mut self,
        demo: &DemoSpec,
        step: &StepSpec,
        sampler: &mut dyn FnMut(SamplePhase),
    ) -> Result<SegmentKind> {
        sampler(SamplePhase::Action);
        let kind = if step.action == "hold" {
            SamplePhase::Idle.sleep_sampled(SamplePhase::hold_duration(step.hold_sec), sampler);
            SegmentKind::Hold
        } else {
            DemoStepExecutor {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .execute(demo, step)?
        };
        sampler(if matches!(kind, SegmentKind::Hold) {
            SamplePhase::Idle
        } else {
            SamplePhase::Action
        });
        if let Some(expect) = &step.expect {
            let label = format!("{}:{}", demo.slug, step.action);
            let snap: Value =
                serde_json::from_str(&self.session.call_checked("read_layout", json!({}))?)?;
            expect.verify_layout(&snap, &label)?;
            if expect.needs_snapshot() {
                let dom_snap: Value = serde_json::from_str(
                    &self.session.call_checked("browser_snapshot", json!({}))?,
                )?;
                expect.verify_snapshot(&dom_snap, &label)?;
            }
        }
        Ok(kind)
    }
}
