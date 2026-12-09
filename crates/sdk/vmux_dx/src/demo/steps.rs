use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Result;
use crate::driver::demo::process::ProcessDriver;

use super::DemoOptions;
use super::browser_actions::DemoBrowserActions;
use super::knowledge_actions::DemoKnowledgeActions;
use super::quality::{RawSegment, SegmentKind};
use super::session::{DemoAgentTurn, DemoPageActions, DemoSession, SpaceRenamer};
use super::spec::{DemoSpec, PaneSpec, StepSpec};
use super::stage::{LayoutBuilder, StageLayout};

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
            let (_, diag) = self
                .session
                .call("read_layout", json!({}))
                .unwrap_or_default();
            return Err(format!("no terminal pane found in active tab: {diag}").into());
        };
        let saved_focused = snap["focused"].clone();
        if pid.is_none()
            && let (Some(pid_str), Some(sid_str)) = (
                term_pane.get("id").and_then(Value::as_str),
                term_pane.pointer("/stacks/0/id").and_then(Value::as_str),
            )
        {
            let mut focused = saved_focused.clone();
            focused["pane"] = json!(pid_str);
            focused["stack"] = json!(sid_str);
            let _ = self.session.call(
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": focused }),
            );
        }
        thread::sleep(Duration::from_millis(1800));
        let send_args = match pid.as_deref() {
            Some(id) => json!({ "terminal": id, "text": command, "enter": true }),
            None => json!({ "text": command, "enter": true }),
        };
        let (serr, stxt) = self.session.call("terminal_send", send_args)?;
        if serr {
            return Err(format!("terminal_send failed: {stxt}").into());
        }
        if let Some(id) = pid.as_deref() {
            let deadline = Instant::now() + Duration::from_secs(14);
            while Instant::now() < deadline {
                if let Ok((false, output)) = self
                    .session
                    .call("read_terminal", json!({ "terminal": id }))
                    && output.lines().count() >= 3
                {
                    break;
                }
                thread::sleep(Duration::from_millis(400));
            }
        } else {
            thread::sleep(Duration::from_millis(1200));
            let _ = self.session.call(
                "update_layout",
                json!({ "tabs": snap["tabs"], "focused": saved_focused }),
            );
        }
        Ok(())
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
            let _ = self
                .session
                .call("browser_navigate", json!({ "url": url }))?;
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
        let _ = self.session.call("create_space", json!({ "name": name }))?;
        let _ = self.session.wait_settled(12.0);
        if let Some(url) = step.url.as_deref() {
            let _ = self.session.call(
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
            let _ = self.session.call("update_layout", payload)?;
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
        let _ = self
            .session
            .call("open_in_new_stack", json!({ "url": url }))?;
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
        let hold = if step.hold_sec.is_finite() && step.hold_sec > 0.0 {
            Duration::try_from_secs_f64(step.hold_sec.min(3600.0))
                .unwrap_or_else(|_| Duration::from_secs_f64(2.8))
        } else {
            Duration::from_secs_f64(2.8)
        };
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
            "start_session" => {
                let agent = demo
                    .agent
                    .as_deref()
                    .ok_or("start_session requires demo.agent")?;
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
            "split_beside" => {
                DemoSplitRunner {
                    session: self.session,
                    builder: self.builder,
                }
                .run(step, hold)?;
                Ok(SegmentKind::Action)
            }
            "browser_fill" | "browser_click" | "browser_scroll" => DemoBrowserActions {
                session: self.session,
            }
            .run(step, hold),
            "write_knowledge" | "patch_knowledge" => DemoKnowledgeActions {
                session: self.session,
            }
            .run(step, hold),
            other => Err(format!("unknown demo step action '{other}'").into()),
        }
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
    ) -> Result<(Vec<f64>, Vec<RawSegment>)> {
        if self.session.wait_settled(24.0).is_none() {
            return Err(format!("[{}] desktop never became ready", demo.slug).into());
        }
        SpaceRenamer(self.session).rename_active(demo.space_name.as_deref());
        DemoPageActions {
            session: self.session,
        }
        .seed_bookmarks(&demo.bookmarks);
        thread::sleep(Duration::from_secs(1));
        let (rerr, rtxt) = self.session.call(
            "record_start",
            json!({ "max_secs": 240, "show_cursor": false }),
        )?;
        if rerr {
            return Err(format!("[{}] record_start failed: {rtxt}", demo.slug).into());
        }
        let t0 = Instant::now();
        let mut marks = vec![0.0];
        let mut segments = Vec::new();
        thread::sleep(Duration::from_secs(1));
        for step in &demo.steps {
            let seg_start = t0.elapsed().as_secs_f64();
            if step.mark {
                marks.push(seg_start.max(0.1));
            }
            let kind = DemoStepExecutor {
                session: self.session,
                builder: self.builder,
                internal_scheme: self.internal_scheme,
            }
            .execute(demo, step)?;
            segments.push(RawSegment {
                start_sec: seg_start,
                end_sec: t0.elapsed().as_secs_f64(),
                kind,
            });
        }
        thread::sleep(Duration::from_millis(1500));
        let (serr, stxt) = self.session.call(
            "record_stop",
            json!({ "dir": raw_dir.display().to_string(), "name": demo.slug }),
        )?;
        if serr {
            return Err(format!("[{}] record_stop failed: {stxt}", demo.slug).into());
        }
        thread::sleep(Duration::from_millis(500));
        Ok((marks, segments))
    }
}

pub(crate) struct ParallelBatch<'a> {
    pub root: &'a Path,
    pub options: &'a DemoOptions,
    pub wallpaper: &'a Path,
    pub out_dir: &'a Path,
}

impl ParallelBatch<'_> {
    #[cfg(test)]
    pub(crate) fn escape_ere(literal: &str) -> String {
        let mut out = String::with_capacity(literal.len() + 8);
        for ch in literal.chars() {
            if matches!(
                ch,
                '\\' | '.' | '+' | '*' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
            ) {
                out.push('\\');
            }
            out.push(ch);
        }
        out
    }

    fn wait_remaining(active: &mut Vec<(String, std::process::Child)>) {
        for (_, mut child) in active.drain(..) {
            let _ = child.wait();
        }
    }

    pub(crate) fn run(&self, vm_slugs: &[String], parallel_slugs: &[String]) -> Result<()> {
        let exe = std::env::current_exe()?;
        for slug in vm_slugs {
            let status = ProcessDriver::spawn_worker_process(
                &exe,
                self.root,
                self.options,
                self.wallpaper,
                self.out_dir,
                slug,
            )?
            .wait()
            .map_err(|e| format!("worker failed for {slug}: {e}"))?;
            if !status.success() {
                return Err(format!("demo worker failed for {slug}").into());
            }
        }
        let mut active = Vec::new();
        for slug in parallel_slugs {
            let child = match ProcessDriver::spawn_worker_process(
                &exe,
                self.root,
                self.options,
                self.wallpaper,
                self.out_dir,
                slug,
            ) {
                Ok(child) => child,
                Err(error) => {
                    Self::wait_remaining(&mut active);
                    return Err(error);
                }
            };
            active.push((slug.clone(), child));
            if active.len() >= self.options.jobs.max(1) {
                let (done_slug, mut child) = active.remove(0);
                let status = match child.wait() {
                    Ok(status) => status,
                    Err(error) => {
                        Self::wait_remaining(&mut active);
                        return Err(error.into());
                    }
                };
                if !status.success() {
                    Self::wait_remaining(&mut active);
                    return Err(format!("demo worker failed for {done_slug}").into());
                }
            }
        }
        while !active.is_empty() {
            let (done_slug, mut child) = active.remove(0);
            let status = match child.wait() {
                Ok(status) => status,
                Err(error) => {
                    Self::wait_remaining(&mut active);
                    return Err(error.into());
                }
            };
            if !status.success() {
                Self::wait_remaining(&mut active);
                return Err(format!("demo worker failed for {done_slug}").into());
            }
        }
        ProcessDriver::merge_worker_manifests(self.out_dir)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_ere_escapes_parentheses_and_dots_in_demo_bundle_path() {
        assert_eq!(
            ParallelBatch::escape_ere("/tmp/Vmux (demo-rec-1234).app"),
            r"/tmp/Vmux \(demo-rec-1234\)\.app"
        );
    }
}
