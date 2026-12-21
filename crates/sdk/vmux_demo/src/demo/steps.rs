use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::Result;

use super::browser_actions::DemoBrowserActions;
use super::knowledge_actions::DemoKnowledgeActions;
use super::quality::{RawSegment, SegmentKind};
use super::session::{DemoAgentTurn, DemoPageActions, DemoSession, SinglePaneNav, SpaceRenamer};
use super::spec::{DemoSpec, PaneSpec, StepSpec};
use super::stage::LayoutBuilder;
use super::telemetry::{SamplePhase, StepLatency};
pub(crate) use super::terminal::DemoTerminalRunner;

pub(crate) struct DemoSplitRunner<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
}

impl DemoSplitRunner<'_> {
    pub(crate) fn stage_ready(&mut self, step: &StepSpec) -> Result<()> {
        let weights = (!step.weights.is_empty()).then_some(step.weights.as_slice());
        let col_weights =
            (!step.column_weights.is_empty()).then_some(step.column_weights.as_slice());
        let has_web = step
            .panes
            .iter()
            .any(|p| p.url.starts_with("http://") || p.url.starts_with("https://"));
        self.stage_beside(&step.panes, weights, col_weights, step.preserve_terminal)?;
        if has_web {
            thread::sleep(Duration::from_millis(4500));
            let _ = self.session.wait_settled(18.0);
            DemoPageActions {
                session: self.session,
            }
            .wait_pane_painted((0.50, 0.14, 0.98, 0.56), 14.0)?;
        } else {
            thread::sleep(Duration::from_millis(1600));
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
                command: &formatted,
            }
            .run()?;
            thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    }

    pub(crate) fn run(&mut self, step: &StepSpec, hold: Duration) -> Result<()> {
        self.stage_ready(step)?;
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
                SinglePaneNav {
                    session: self.session,
                    url: &url,
                }
                .open_only()?;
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
            && let Some(payload) = super::stage::TabLayoutBuilder(self.builder).build(&snap, step)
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
                    step,
                }
                .run(hold)
            }
            "verify_state" => {
                let _ = self.session.wait_settled(10.0);
                thread::sleep(hold);
                Ok(SegmentKind::Hold)
            }
            "write_knowledge" | "patch_knowledge" => DemoKnowledgeActions {
                session: self.session,
                step,
            }
            .run(hold),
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
            agent,
        }
        .run(prompt, Some(cwd), max_wait)?;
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
        SpaceRenamer {
            session: self.session,
            name: demo.space_name.as_deref(),
        }
        .rename_active();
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
        let t0 = SystemTime::now();
        let elapsed = || {
            SystemTime::now()
                .duration_since(t0)
                .unwrap_or_default()
                .as_secs_f64()
        };
        let (mut marks, mut segments, mut latencies) = (vec![0.0], Vec::new(), Vec::new());
        SamplePhase::Idle.sleep_sampled(Duration::from_secs(1), sampler);
        for step in &demo.steps {
            let seg_start = elapsed();
            let (recorded_start, kind) = RecordedStep {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .run(demo, step, seg_start, &elapsed, &mut marks, sampler)?;
            let seg_end = elapsed();
            latencies.push(StepLatency {
                action: step.action.clone(),
                duration_ms: ((seg_end - seg_start).max(0.0) * 1000.0).round() as u64,
                settle_ms: self.session.take_settle_samples(),
            });
            segments.push(RawSegment {
                start_sec: recorded_start,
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
}

struct RecordedStep<'a> {
    session: &'a mut DemoSession,
    builder: &'a LayoutBuilder<'a>,
    internal_scheme: &'a str,
}

impl RecordedStep<'_> {
    fn run(
        &mut self,
        demo: &DemoSpec,
        step: &StepSpec,
        seg_start: f64,
        elapsed: &dyn Fn() -> f64,
        marks: &mut Vec<f64>,
        sampler: &mut dyn FnMut(SamplePhase),
    ) -> Result<(f64, SegmentKind)> {
        sampler(SamplePhase::Action);
        let (recorded_start, kind) = if step.action == "split_beside" {
            DemoSplitRunner {
                session: self.session,
                builder: self.builder,
            }
            .stage_ready(step)?;
            let ready_at = elapsed();
            if step.mark {
                marks.push(ready_at.max(0.1));
            }
            SamplePhase::Idle.sleep_sampled(SamplePhase::hold_duration(step.hold_sec), sampler);
            (ready_at, SegmentKind::Hold)
        } else {
            if step.mark {
                marks.push(seg_start.max(0.1));
            }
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
            (seg_start, kind)
        };
        sampler(if matches!(kind, SegmentKind::Hold) {
            SamplePhase::Idle
        } else {
            SamplePhase::Action
        });
        if let Some(expect) = &step.expect {
            let label = format!("{}:{}", demo.slug, step.action);
            super::qa::DemoExpectVerifier {
                session: self.session,
                expect,
            }
            .verify(&label)?;
        }
        Ok((recorded_start, kind))
    }
}
