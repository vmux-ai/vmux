use std::error::Error;
use std::mem;
use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::Result;

use super::browser_actions::DemoBrowserActions;
use super::knowledge_actions::DemoKnowledgeActions;
use super::qa::DemoExpectVerifier;
use super::quality::{PngSurface, RawSegment, SegmentKind};
use super::session::{DemoAgentTurn, DemoPageActions, DemoSession, SinglePaneNav, SpaceRenamer};
use super::spec::{DemoSpec, StepSpec};
use super::stage::{LayoutBuilder, TabLayoutBuilder};
use super::telemetry::{SamplePhase, StepLatency};
pub(crate) use super::terminal::DemoTerminalRunner;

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
            if let Ok((false, txt)) = runner.session.call("read_layout", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(payload) = Option::<Value>::from(&TabLayoutBuilder {
                    builder: runner.builder,
                    snap: &snap,
                    step,
                })
            {
                let (uerr, _) = runner.session.call("update_layout", payload)?;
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
            let _ = runner.session.wait_settled(18.0);
            let _ = <(Vec<u8>, PngSurface)>::try_from(DemoPageActions {
                session: runner.session,
                region: (0.50, 0.14, 0.98, 0.56),
                timeout_sec: 14.0,
            })?;
        } else {
            thread::sleep(Duration::from_millis(1600));
            let _ = runner.session.wait_settled(12.0);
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

pub(crate) struct DemoNavRunner<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
    pub internal_scheme: &'a str,
}

impl TryFrom<(DemoNavRunner<'_>, &StepSpec, Duration)> for SegmentKind {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((runner, step, hold): (DemoNavRunner<'_>, &StepSpec, Duration)) -> Result<Self> {
        let fmt_tpl = |raw: &str| {
            raw.replace("{repo}", &runner.builder.repo.display().to_string())
                .replace(
                    "{workspace}",
                    &runner.builder.workspace.display().to_string(),
                )
                .replace("{docker_sock}", runner.builder.docker_sock)
        };
        match step.action.as_str() {
            "navigate" => {
                let url = fmt_tpl(step.url.as_deref().unwrap_or(""));
                if url.starts_with(runner.internal_scheme) {
                    let (err, _) = runner
                        .session
                        .call("open_in_new_stack", json!({ "url": url }))?;
                    if err {
                        let _ = runner
                            .session
                            .call("browser_navigate", json!({ "url": url }))?;
                    }
                } else {
                    let (err, _) = runner
                        .session
                        .call("browser_navigate", json!({ "url": url }))?;
                    if err {
                        <()>::try_from(SinglePaneNav {
                            session: runner.session,
                            url: &url,
                        })?;
                    }
                }
                let _ = runner.session.wait_settled(14.0);
                if url.starts_with("http://") || url.starts_with("https://") {
                    let _ = <(Vec<u8>, PngSurface)>::try_from(DemoPageActions {
                        session: runner.session,
                        region: (0.20, 0.14, 0.98, 0.95),
                        timeout_sec: 14.0,
                    })?;
                }
            }
            "open_file" => {
                let raw_path = step.path.as_deref().ok_or("open_file step requires path")?;
                let mut args = json!({ "path": fmt_tpl(raw_path), "focus": true });
                if let Some(dir) = step.direction.as_deref() {
                    args["direction"] = json!(dir);
                }
                let (err, txt) = runner.session.call("open_file", args)?;
                if err {
                    return Err(format!("open_file failed: {txt}").into());
                }
                let _ = runner.session.wait_settled(10.0);
            }
            "create_space" => {
                thread::sleep(Duration::from_secs(1));
                let name = step.space_name.as_deref().unwrap_or("Workspace");
                runner
                    .session
                    .call_checked("create_space", json!({ "name": name }))?;
                let _ = runner.session.wait_settled(12.0);
                if let Some(url) = step.url.as_deref() {
                    runner
                        .session
                        .call_checked("browser_navigate", json!({ "url": fmt_tpl(url) }))?;
                    let _ = runner.session.wait_settled(12.0);
                }
            }
            "add_tab" => {
                if let Ok((false, txt)) = runner.session.call("read_layout", json!({}))
                    && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                    && let Some(payload) = Option::<Value>::from(TabLayoutBuilder {
                        builder: runner.builder,
                        snap: &snap,
                        step,
                    })
                {
                    runner.session.call_checked("update_layout", payload)?;
                }
                let _ = runner.session.wait_settled(10.0);
            }
            "open_in_new_stack" => {
                let url = fmt_tpl(step.url.as_deref().unwrap_or(""));
                runner
                    .session
                    .call_checked("open_in_new_stack", json!({ "url": url }))?;
                let _ = runner.session.wait_settled(12.0);
            }
            other => return Err(format!("unknown navigation step action '{other}'").into()),
        }
        thread::sleep(hold);
        Ok(Self::Action)
    }
}

pub(crate) struct DemoStepExecutor<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
    pub internal_scheme: &'a str,
}

impl TryFrom<(DemoStepExecutor<'_>, &DemoSpec, &StepSpec)> for SegmentKind {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (executor, demo, step): (DemoStepExecutor<'_>, &DemoSpec, &StepSpec),
    ) -> Result<Self> {
        let hold = Duration::from_secs_f64(if step.hold_sec.is_finite() && step.hold_sec > 0.0 {
            step.hold_sec.min(3600.0)
        } else {
            2.8
        });
        match step.action.as_str() {
            "hold" => {
                thread::sleep(hold);
                Ok(Self::Hold)
            }
            "navigate" | "open_file" | "create_space" | "add_tab" | "open_in_new_stack" => {
                Self::try_from((
                    DemoNavRunner {
                        session: executor.session,
                        builder: executor.builder,
                        internal_scheme: executor.internal_scheme,
                    },
                    step,
                    hold,
                ))
            }
            "wait_visual_ready" => {
                let _ = <(Vec<u8>, PngSurface)>::try_from(DemoPageActions {
                    session: executor.session,
                    region: (0.20, 0.14, 0.98, 0.95),
                    timeout_sec: 14.0,
                })?;
                thread::sleep(hold);
                Ok(Self::Hold)
            }
            "start_session" => Self::try_from((
                DemoSessionStarter {
                    session: executor.session,
                    builder: executor.builder,
                },
                demo,
                step,
                hold,
            )),
            "split_beside" => {
                <()>::try_from(DemoSplitRunner {
                    session: executor.session,
                    builder: executor.builder,
                    step,
                })?;
                thread::sleep(hold);
                Ok(Self::Action)
            }
            "browser_fill" | "browser_click" | "browser_scroll" | "browser_key" => {
                Self::try_from((
                    DemoBrowserActions {
                        session: executor.session,
                        step,
                    },
                    hold,
                ))
            }
            "verify_state" => {
                let _ = executor.session.wait_settled(10.0);
                thread::sleep(hold);
                Ok(Self::Hold)
            }
            "write_knowledge" | "patch_knowledge" => Self::try_from((
                DemoKnowledgeActions {
                    session: executor.session,
                    step,
                },
                hold,
            )),
            other => Err(format!("unknown demo step action '{other}'").into()),
        }
    }
}

struct DemoSessionStarter<'a> {
    session: &'a mut DemoSession,
    builder: &'a LayoutBuilder<'a>,
}

impl TryFrom<(DemoSessionStarter<'_>, &DemoSpec, &StepSpec, Duration)> for SegmentKind {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (starter, demo, step, hold): (DemoSessionStarter<'_>, &DemoSpec, &StepSpec, Duration),
    ) -> Result<Self> {
        let agent = step
            .agent
            .as_deref()
            .or(demo.agent.as_deref())
            .ok_or("start_session requires demo.agent or step.agent")?;
        let prompt = step
            .prompt
            .as_deref()
            .ok_or("start_session requires prompt")?;
        let fallback_cwd = starter.builder.workspace.as_path();
        let cwd = if demo.use_repo_cwd {
            starter.builder.repo
        } else {
            fallback_cwd
        };
        let max_wait = if step.max_wait_sec > 0.0 {
            step.max_wait_sec
        } else {
            35.0
        };
        <()>::try_from(DemoAgentTurn {
            session: starter.session,
            agent,
            prompt,
            cwd: Some(cwd),
            max_wait_sec: max_wait,
        })?;
        thread::sleep(hold);
        Ok(Self::Thinking)
    }
}

pub(crate) struct DemoRecorder<'a> {
    pub session: &'a mut DemoSession,
    pub builder: &'a LayoutBuilder<'a>,
    pub internal_scheme: &'a str,
    pub demo: &'a DemoSpec,
    pub raw_dir: &'a Path,
    pub sampler: &'a mut dyn FnMut(SamplePhase),
}

impl TryFrom<DemoRecorder<'_>> for (Vec<f64>, Vec<RawSegment>, Vec<StepLatency>) {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(recorder: DemoRecorder<'_>) -> Result<Self> {
        let DemoRecorder {
            session,
            builder,
            internal_scheme,
            demo,
            raw_dir,
            sampler,
        } = recorder;
        if session.wait_settled(24.0).is_none() {
            return Err(format!("[{}] desktop never became ready", demo.slug).into());
        }
        let _ = mem::take(&mut session.settle_ms);
        let _ = bool::from(SpaceRenamer {
            session,
            name: demo.space_name.as_deref(),
        });
        for bm in &demo.bookmarks {
            let tool = if bm.pinned {
                "bookmark_pin"
            } else {
                "bookmark_add"
            };
            let _ = session.call(tool, json!({ "url": bm.url, "title": bm.title }));
        }
        let _ = SamplePhase::from((SamplePhase::Setup, Duration::from_secs(1), &mut *sampler));
        let (rerr, rtxt) = session.call(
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
        let _ = SamplePhase::from((SamplePhase::Idle, Duration::from_secs(1), &mut *sampler));
        for step in &demo.steps {
            let seg_start = elapsed();
            let (recorded_start, kind) = <(f64, SegmentKind)>::try_from(RecordedStep {
                session,
                builder,
                internal_scheme,
                demo,
                step,
                seg_start,
                elapsed: &elapsed,
                marks: &mut marks,
                sampler,
            })?;
            let seg_end = elapsed();
            latencies.push(StepLatency {
                action: step.action.clone(),
                duration_ms: ((seg_end - seg_start).max(0.0) * 1000.0).round() as u64,
                settle_ms: mem::take(&mut session.settle_ms),
            });
            segments.push(RawSegment {
                start_sec: recorded_start,
                end_sec: seg_end,
                kind,
            });
        }
        let _ = SamplePhase::from((
            SamplePhase::Idle,
            Duration::from_millis(1500),
            &mut *sampler,
        ));
        let (serr, stxt) = session.call(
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
    demo: &'a DemoSpec,
    step: &'a StepSpec,
    seg_start: f64,
    elapsed: &'a dyn Fn() -> f64,
    marks: &'a mut Vec<f64>,
    sampler: &'a mut dyn FnMut(SamplePhase),
}

impl TryFrom<RecordedStep<'_>> for (f64, SegmentKind) {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(recorded: RecordedStep<'_>) -> Result<Self> {
        let RecordedStep {
            session,
            builder,
            internal_scheme,
            demo,
            step,
            seg_start,
            elapsed,
            marks,
            sampler,
        } = recorded;
        sampler(SamplePhase::Action);
        let hold = Duration::from_secs_f64(if step.hold_sec.is_finite() && step.hold_sec > 0.0 {
            step.hold_sec.min(3600.0)
        } else {
            2.8
        });
        let (recorded_start, kind) = if step.action == "split_beside" {
            <()>::try_from(DemoSplitRunner {
                session,
                builder,
                step,
            })?;
            let ready_at = elapsed();
            if step.mark {
                marks.push(ready_at.max(0.1));
            }
            let _ = SamplePhase::from((SamplePhase::Idle, hold, &mut *sampler));
            (ready_at, SegmentKind::Hold)
        } else {
            if step.mark {
                marks.push(seg_start.max(0.1));
            }
            let kind = if step.action == "hold" {
                let _ = SamplePhase::from((SamplePhase::Idle, hold, &mut *sampler));
                SegmentKind::Hold
            } else {
                SegmentKind::try_from((
                    DemoStepExecutor {
                        session,
                        builder,
                        internal_scheme,
                    },
                    demo,
                    step,
                ))?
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
            <()>::try_from(DemoExpectVerifier {
                session,
                expect,
                label: &label,
            })?;
        }
        Ok((recorded_start, kind))
    }
}
