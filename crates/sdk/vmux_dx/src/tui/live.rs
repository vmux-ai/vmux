use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_job::JobWake;

use crate::driver::tui::{LiveProgress, Terminal, TerminalSession};
use crate::signals::SignalDriver;
use crate::tui_render::live_expanded::ExpandedLiveView;
use crate::tui_render::progress::{LiveBoxRenderer, LiveStepRow, LiveStepState};
use crate::tui_render::{CleanPrompt, Cockpit, CockpitInput, TerminalMode};
use crate::{Artifact, Completed, Predecessor, Predecessors, Running, Step};

use super::progress::StepCounter;
use super::{
    Hud, HudSession, LockWaitTiming, PassthroughStep, PresentSet, ResultOperations,
    ResultPresented, StepTiming,
};

pub(super) struct HudLivePlugin;

impl bevy_app::Plugin for HudLivePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (poll_input, render, present_results)
                .chain()
                .in_set(PresentSet::Live),
        );
    }
}

type ActiveSteps<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Name, &'static ChildOf, &'static StepTiming),
    (With<Step>, With<Running>, Without<PassthroughStep>),
>;

type PendingSteps<'w, 's> =
    Query<'w, 's, &'static ChildOf, (With<Step>, Without<Completed>, Without<PassthroughStep>)>;

type AllSteps<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static ChildOf,
        Option<&'static Predecessor>,
        Option<&'static Predecessors>,
        Has<Running>,
        Has<Completed>,
        &'static OperationState,
        Option<&'static StepTiming>,
    ),
    With<Step>,
>;

#[allow(clippy::too_many_arguments)]
fn poll_input(
    active_steps: ActiveSteps,
    pending_steps: PendingSteps,
    cockpits: Query<(), With<Cockpit>>,
    prompts: Query<(), With<CleanPrompt>>,
    sessions: Query<(Entity, &HudSession), Without<vmux_ecs::cli::CliResult>>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut session: ResMut<TerminalSession>,
    wake: Res<JobWake>,
) {
    if !mode.interactive || !cockpits.is_empty() || !prompts.is_empty() {
        return;
    }
    let active_root = active_steps
        .iter()
        .next()
        .map(|(_, _, parent, _)| parent.parent())
        .or_else(|| pending_steps.iter().next().map(ChildOf::parent));
    let has_live = !hud.active_passthrough
        && (hud.active_lock.is_some() || hud.bootstrap_compile.is_some() || active_root.is_some());
    let silent = active_root
        .and_then(|root| sessions.get(root).ok())
        .or_else(|| sessions.iter().next())
        .is_some_and(|(_, s)| s.silent);
    if !has_live || silent {
        if hud.live_session_active {
            crate::driver::tui::TerminalSessionMut(&mut session).deactivate();
            hud.live_session_active = false;
            hud.expanded = false;
        }
        return;
    }
    if cfg!(test) {
        return;
    }
    if crate::driver::tui::TerminalSessionMut(&mut session)
        .ensure_active(hud.expanded, wake.0.clone())
        .is_err()
    {
        hud.live_session_active = false;
        hud.expanded = false;
        return;
    }
    crate::driver::tui::LiveWriterMut(&mut hud.writer).stop_ticker();
    hud.live_session_active = true;
    let Ok(polled) = crate::driver::tui::TerminalSessionMut(&mut session).poll_keys() else {
        return;
    };
    if polled.is_empty() {
        return;
    }
    let visible = usize::from(Terminal::size().1).saturating_sub(6).max(1);
    let max_scroll = LiveProgress::recent_logs().len().saturating_sub(visible);
    let key_controller = LiveKeyController(max_scroll);
    for input in polled {
        key_controller.apply(input, &mut hud, &mut session, &wake);
    }
}

#[derive(Clone, Copy)]
struct LiveKeyController(usize);

impl LiveKeyController {
    fn apply(
        self,
        input: CockpitInput,
        hud: &mut Hud,
        session: &mut TerminalSession,
        wake: &JobWake,
    ) {
        match input {
            CockpitInput::ToggleExpand => {
                hud.expanded = !hud.expanded;
                if hud.expanded {
                    hud.follow_logs = true;
                }
                let _ = crate::driver::tui::TerminalSessionMut(session)
                    .ensure_active(hud.expanded, wake.0.clone());
            }
            CockpitInput::Escape if hud.expanded => {
                hud.expanded = false;
                let _ = crate::driver::tui::TerminalSessionMut(session)
                    .ensure_active(false, wake.0.clone());
            }
            CockpitInput::ToggleSidebar if hud.expanded => {
                hud.sidebar_open = !hud.sidebar_open;
                if !hud.sidebar_open && !hud.focus_logs {
                    hud.focus_logs = true;
                }
            }
            CockpitInput::ZoomPane if hud.expanded => {
                hud.zoomed = !hud.zoomed;
            }
            CockpitInput::Tab | CockpitInput::NextPane if hud.expanded => {
                if hud.sidebar_open || hud.embedded_page {
                    hud.focus_logs = !hud.focus_logs;
                }
            }
            CockpitInput::Up if hud.expanded => {
                if hud.focus_logs {
                    if hud.follow_logs {
                        hud.follow_logs = false;
                        hud.log_scroll = self.0;
                    }
                    hud.log_scroll = hud.log_scroll.saturating_sub(1);
                } else {
                    hud.step_scroll = hud.step_scroll.saturating_sub(1);
                }
            }
            CockpitInput::Down if hud.expanded => {
                if hud.focus_logs && !hud.follow_logs {
                    hud.log_scroll = (hud.log_scroll + 1).min(self.0);
                    if hud.log_scroll >= self.0 {
                        hud.follow_logs = true;
                    }
                } else if !hud.focus_logs {
                    hud.step_scroll = hud.step_scroll.saturating_add(1);
                }
            }
            CockpitInput::ToggleFollow if hud.expanded => {
                hud.follow_logs = !hud.follow_logs;
                if !hud.follow_logs {
                    hud.log_scroll = self.0;
                }
            }
            CockpitInput::Interrupt => SignalDriver::request_interrupt(),
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render(
    active_steps: ActiveSteps,
    step_rows: StepOrderCollector,
    counter: StepCounter,
    pending_locks: Query<(), With<LockWaitTiming>>,
    cockpits: Query<(), With<Cockpit>>,
    prompts: Query<(), With<CleanPrompt>>,
    sessions: Query<(Entity, &HudSession)>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut session: ResMut<TerminalSession>,
    wake: Res<JobWake>,
) {
    if !mode.interactive || hud.active_passthrough || !cockpits.is_empty() || !prompts.is_empty() {
        return;
    }
    if hud.last_tick.elapsed() >= Duration::from_millis(150) {
        hud.frame = hud.frame.wrapping_add(1);
        hud.last_tick = Instant::now();
    }
    let first_session = sessions.iter().next().map(|(entity, _)| entity);
    let first_active_root = active_steps
        .iter()
        .next()
        .map(|(_, _, parent, _)| parent.parent());
    let (root_opt, active_banner) = LiveTargetResolver(&wake).resolve(
        first_active_root,
        pending_locks.is_empty(),
        first_session,
        &mut hud,
    );
    if root_opt.is_none() && active_banner.is_none() {
        return;
    }
    let hud_session = root_opt.and_then(|root| sessions.get(root).ok().map(|(_, s)| s));
    if hud_session.is_some_and(|s| s.silent) {
        return;
    }
    let (done, total) = root_opt.map_or((0, 0), |root| counter.counts(root));
    let steps_vec = step_rows.collect(root_opt);
    let (cols, rows) = Terminal::size();
    let rmode = TerminalMode {
        width: cols,
        ..*mode
    };
    let cmd = hud_session.map_or("build", |s| s.command.as_str());
    let branch = hud_session.and_then(|s| s.branch.as_deref());
    let profile = hud_session.and_then(|s| s.profile.as_deref());
    let free = hud_session.and_then(|s| s.free_bytes);
    let elapsed = hud_session.map_or(Duration::ZERO, |s| s.started.elapsed());
    let compiled = LiveProgress::compiled_count();
    let banner = active_banner
        .as_ref()
        .map(|(n, d, dur)| (*n, d.as_deref(), *dur));
    let logs = LiveProgress::recent_logs();
    if hud.live_session_active && hud.expanded {
        let frame = ExpandedLiveView {
            mode: rmode,
            cols,
            rows,
            frame: hud.frame,
            command: cmd,
            branch,
            profile,
            free_bytes: free,
            session_elapsed: elapsed,
            completed: done,
            total,
            compiled_crates: compiled,
            active_banner: banner,
            steps: &steps_vec,
            logs: &logs,
            log_state: (hud.log_scroll, hud.follow_logs),
            layout_state: (
                hud.sidebar_open,
                hud.zoomed,
                hud.focus_logs,
                hud.step_scroll,
                hud.embedded_page,
            ),
        }
        .render();
        crate::driver::tui::TerminalSessionMut(&mut session).flush_screen(&frame);
        return;
    }
    let block = LiveBoxRenderer {
        mode: rmode,
        frame: hud.frame,
        command: cmd,
        branch,
        profile,
        free_bytes: free,
        session_elapsed: elapsed,
        completed: done,
        total,
        compiled_crates: compiled,
        active_banner: banner,
        steps: &steps_vec,
        recent_logs: &logs,
    }
    .render();
    if hud.live_session_active {
        crate::driver::tui::TerminalSessionMut(&mut session).flush_inline(&format!("{block}\n"));
    } else {
        crate::driver::tui::LiveWriterMut(&mut hud.writer).draw_transient(&block);
    }
}

type LiveBanner = (&'static str, Option<String>, Duration);

struct LiveTargetResolver<'a>(&'a JobWake);

impl LiveTargetResolver<'_> {
    fn resolve(
        &self,
        first_active_root: Option<Entity>,
        pending_locks_empty: bool,
        first_session: Option<Entity>,
        hud: &mut Hud,
    ) -> (Option<Entity>, Option<LiveBanner>) {
        let lock_info = hud.active_lock.as_ref().map(|(_, target, started)| {
            (
                crate::tui_render::CompactPath(target).fit(32),
                started.elapsed(),
            )
        });
        if let Some((compact, elapsed)) = lock_info {
            if !hud.live_session_active {
                crate::driver::tui::LiveWriterMut(&mut hud.writer).start_ticker(self.0.0.clone());
            }
            let detail = LiveProgress::lock_holder().unwrap_or(compact);
            return (
                first_session,
                Some(("Waiting for target lock", Some(detail), elapsed)),
            );
        }
        if let Some((_, started)) = hud.bootstrap_compile {
            if !hud.live_session_active {
                crate::driver::tui::LiveWriterMut(&mut hud.writer).start_ticker(self.0.0.clone());
            }
            return (
                first_session,
                Some((
                    "Updating development CLI",
                    LiveProgress::current(),
                    started.elapsed(),
                )),
            );
        }
        let Some(root) = first_active_root else {
            if !hud.live_session_active {
                if pending_locks_empty {
                    crate::driver::tui::LiveWriterMut(&mut hud.writer).stop_ticker();
                }
                crate::driver::tui::LiveWriterMut(&mut hud.writer).clear_transient();
            }
            return (None, None);
        };
        (Some(root), None)
    }
}

#[derive(SystemParam)]
struct StepOrderCollector<'w, 's> {
    all_steps: AllSteps<'w, 's>,
}

impl StepOrderCollector<'_, '_> {
    fn collect(&self, root: Option<Entity>) -> Vec<LiveStepRow> {
        let Some(root) = root else {
            return Vec::new();
        };
        let live_detail = LiveProgress::current();
        let mut indegree: HashMap<Entity, usize> = HashMap::new();
        let mut dependents: HashMap<Entity, Vec<Entity>> = HashMap::new();
        let mut rows: HashMap<Entity, LiveStepRow> = HashMap::new();
        for (entity, name, parent, pred, preds, running, completed, state, timing) in
            &self.all_steps
        {
            if parent.parent() != root {
                continue;
            }
            let st = match (*state == OperationState::Failed, completed, running) {
                (true, _, _) => LiveStepState::Failed,
                (_, true, _) => LiveStepState::Done,
                (_, _, true) => LiveStepState::Running,
                _ => LiveStepState::Pending,
            };
            let dur = timing.map(|t| t.finished.unwrap_or_else(|| t.started.elapsed()));
            let detail = running.then(|| live_detail.clone()).flatten();
            let mut count = 0usize;
            for dep in pred
                .map(|p| p.0)
                .into_iter()
                .chain(preds.into_iter().flat_map(|ps| ps.0.iter().copied()))
            {
                dependents.entry(dep).or_default().push(entity);
                count += 1;
            }
            indegree.insert(entity, count);
            rows.insert(entity, (name.as_str().to_string(), st, dur, detail));
        }
        let mut queue: VecDeque<Entity> = indegree
            .iter()
            .filter_map(|(&entity, &deg)| (deg == 0).then_some(entity))
            .collect();
        let mut ordered = Vec::with_capacity(rows.len());
        while let Some(entity) = queue.pop_front() {
            if let Some(row) = rows.remove(&entity) {
                ordered.push(row);
            }
            for child in dependents.remove(&entity).into_iter().flatten() {
                if let Some(deg) = indegree.get_mut(&child) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        queue.push_back(child);
                    }
                }
            }
        }
        ordered.extend(rows.into_values());
        ordered
    }
}

fn present_results(
    mut results: ResultOperations,
    artifacts: Query<&Artifact, With<vmux_ecs::Ready>>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut session: ResMut<TerminalSession>,
    mut commands: Commands,
) {
    for (entity, mut result, hud_session, diagnostic, children) in &mut results {
        let failure_tail = LiveProgress::take_failure_tail();
        LiveProgress::set_quiet(false);
        LiveProgress::clear();
        if hud.live_session_active {
            crate::driver::tui::TerminalSessionMut(&mut session).deactivate();
            hud.live_session_active = false;
            hud.expanded = false;
        }
        crate::driver::tui::LiveWriterMut(&mut hud.writer).stop_ticker();
        crate::driver::tui::LiveWriterMut(&mut hud.writer).clear_transient();
        commands.entity(entity).insert(ResultPresented);
        if !failure_tail.is_empty() {
            crate::driver::tui::LiveWriterMut(&mut hud.writer)
                .write_stderr(&format!("{}\n", failure_tail.join("\n")));
        }
        let ready_artifacts: Vec<PathBuf> = children
            .into_iter()
            .flat_map(|list| list.iter())
            .filter_map(|child| artifacts.get(child).ok().map(|a| a.0.clone()))
            .collect();
        if !mode.interactive || hud_session.is_some_and(|s| s.silent) {
            PlainResultWriter(&mut hud).write(hud_session, diagnostic, &ready_artifacts, &result.0);
            continue;
        }
        match &result.0 {
            Ok(0) => {
                if let Some(s) = hud_session.filter(|s| s.header_shown) {
                    let artifact = ready_artifacts
                        .last()
                        .or(s.artifact.as_ref())
                        .map(PathBuf::as_path);
                    let cmd = if s.command == "cache clean" && !s.clean_applied {
                        "cache clean preview"
                    } else {
                        s.command.as_str()
                    };
                    let card = crate::tui_render::SummaryRenderer(*mode).summary_card(
                        cmd,
                        (s.branch.as_deref(), s.commit.as_deref()),
                        s.profile.as_deref(),
                        artifact,
                        s.free_bytes,
                        s.started.elapsed(),
                    );
                    crate::driver::tui::LiveWriterMut(&mut hud.writer).write_block(&card);
                }
            }
            Ok(_) => {
                if let Some(d) = diagnostic {
                    crate::driver::tui::LiveWriterMut(&mut hud.writer).write_block(
                        &crate::tui_render::PromptRenderer(*mode)
                            .error_card(&d.0, crate::tui_render::ErrorHint(&d.0).suggest()),
                    );
                }
            }
            Err(error) => {
                crate::driver::tui::LiveWriterMut(&mut hud.writer).write_block(
                    &crate::tui_render::PromptRenderer(*mode)
                        .error_card(error, crate::tui_render::ErrorHint(error).suggest()),
                );
                result.0 = Ok(1);
            }
        }
    }
}

struct PlainResultWriter<'a>(&'a mut Hud);

impl PlainResultWriter<'_> {
    fn write(
        self,
        hud_session: Option<&HudSession>,
        diagnostic: Option<&super::FailedDiagnostic>,
        ready_artifacts: &[PathBuf],
        outcome: &Result<u8, String>,
    ) {
        if let Some(line) = hud_session.and_then(|s| s.pending_check_storage.as_deref()) {
            crate::driver::tui::LiveWriterMut(&mut self.0.writer).write_stdout(line);
        }
        match outcome {
            Ok(0) => {
                for path in ready_artifacts {
                    crate::driver::tui::LiveWriterMut(&mut self.0.writer)
                        .write_stdout(&format!("Ready artifact: {}\n", path.display()));
                }
            }
            Ok(_) => {
                if let Some(d) = diagnostic {
                    crate::driver::tui::LiveWriterMut(&mut self.0.writer)
                        .write_stderr(&format!("vmux: {}\n", d.0));
                }
            }
            Err(_) => {}
        }
    }
}
