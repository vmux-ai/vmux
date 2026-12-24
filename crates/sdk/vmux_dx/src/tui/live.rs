use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_job::JobWake;

use crate::tui_render::live_expanded::ExpandedLiveView;
use crate::tui_render::progress::{LiveBoxRenderer, LiveStepRow, LiveStepState};
use crate::tui_render::{CleanPrompt, Cockpit, CockpitInput, CompactPath, TerminalMode};
use crate::{Completed, Predecessor, Predecessors, Running, Step};

use super::progress_feed::ProgressFeed;
use super::{Hud, HudSession, LockWaitTiming, PassthroughStep, PresentSet, StepTiming, TerminalIo};

pub(super) struct HudLivePlugin;

impl bevy_app::Plugin for HudLivePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (poll_input, render).chain().in_set(PresentSet::Live),
        );
    }
}

type PollSteps<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        Has<Running>,
        Has<StepTiming>,
        Has<Completed>,
    ),
    (With<Step>, Without<PassthroughStep>),
>;

type BlockingModals<'w, 's> = Query<'w, 's, (), Or<(With<Cockpit>, With<CleanPrompt>)>>;

type AllSteps<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Name>,
        &'static ChildOf,
        Option<&'static Predecessor>,
        Option<&'static Predecessors>,
        Has<Running>,
        Has<Completed>,
        Has<PassthroughStep>,
        Option<&'static OperationState>,
        Option<&'static StepTiming>,
    ),
    With<Step>,
>;

fn poll_input(
    steps: PollSteps,
    modals: BlockingModals,
    sessions: Query<(Entity, &HudSession), Without<vmux_ecs::cli::CliResult>>,
    mode: Res<TerminalMode>,
    mut target: LiveTarget,
) {
    if !mode.interactive || !modals.is_empty() {
        return;
    }
    let mut running_root = None;
    let mut pending_root = None;
    for (parent, running, has_timing, completed) in &steps {
        if running && has_timing && running_root.is_none() {
            running_root = Some(parent.parent());
            break;
        }
        if !completed && pending_root.is_none() {
            pending_root = Some(parent.parent());
        }
    }
    let active_root = running_root.or(pending_root);
    let has_live = !target.hud.active_passthrough
        && (target.hud.active_lock.is_some()
            || target.hud.bootstrap_compile.is_some()
            || active_root.is_some()
            || (target.hud.expanded && !sessions.is_empty()));
    let silent = active_root
        .and_then(|root| sessions.get(root).ok())
        .or_else(|| sessions.iter().next())
        .is_some_and(|(_, s)| s.silent);
    if !has_live || silent {
        if target.hud.live_session_active {
            target.io.deactivate();
            (target.hud.live_session_active, target.hud.expanded) = (false, false);
        }
        return;
    }
    if cfg!(test) {
        return;
    }
    if target
        .io
        .ensure_active(target.hud.expanded, target.wake.0.clone())
        .is_err()
    {
        target.hud.live_session_active = false;
        target.hud.expanded = false;
        return;
    }
    target.io.stop_ticker();
    target.hud.live_session_active = true;
    let Ok(polled) = target.io.poll_keys() else {
        return;
    };
    if polled.is_empty() {
        return;
    }
    let visible = usize::from(crate::platform::TerminalSize::from(()).0.1)
        .saturating_sub(6)
        .max(1);
    let max_scroll = ProgressFeed::global()
        .recent_logs()
        .len()
        .saturating_sub(visible);
    let key_controller = LiveKeyController(max_scroll);
    for input in polled {
        if let Some(alt_screen) = key_controller.apply(input, &mut target.hud) {
            let _ = target.io.ensure_active(alt_screen, target.wake.0.clone());
        }
    }
}

#[derive(Clone, Copy)]
struct LiveKeyController(usize);

impl LiveKeyController {
    fn apply(self, input: CockpitInput, hud: &mut Hud) -> Option<bool> {
        match input {
            CockpitInput::ToggleExpand => {
                hud.expanded = !hud.expanded;
                if hud.expanded {
                    hud.follow_logs = true;
                }
                return Some(hud.expanded);
            }
            CockpitInput::Escape if hud.expanded => {
                hud.expanded = false;
                return Some(false);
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
            CockpitInput::Interrupt => {
                let _ = crate::platform::SignalInterruptRequested::from(());
            }
            _ => {}
        }
        None
    }
}

fn render(
    all_steps: AllSteps,
    pending_locks: Query<(), With<LockWaitTiming>>,
    modals: BlockingModals,
    sessions: Query<(Entity, &HudSession)>,
    mode: Res<TerminalMode>,
    mut target: LiveTarget,
) {
    if !mode.interactive || target.hud.active_passthrough || !modals.is_empty() {
        return;
    }
    if target.hud.last_tick.elapsed() >= Duration::from_millis(150) {
        target.hud.frame = target.hud.frame.wrapping_add(1);
        target.hud.last_tick = Instant::now();
    }
    let first_session = sessions.iter().next().map(|(entity, _)| entity);
    let first_active_root = FirstActiveRoot::from(&all_steps).0;
    let (root_opt, active_banner) =
        target.resolve(first_active_root, pending_locks.is_empty(), first_session);
    if root_opt.is_none() && active_banner.is_none() {
        return;
    }
    let hud_session = root_opt.and_then(|root| sessions.get(root).ok().map(|(_, s)| s));
    if hud_session.is_some_and(|s| s.silent) {
        return;
    }
    let (done, total) = root_opt.map_or((0, 0), |root| StepCounts::from((&all_steps, root)).0);
    let steps_vec = OrderedLiveSteps::from((&all_steps, root_opt)).0;
    let (cols, rows) = crate::platform::TerminalSize::from(()).0;
    let rmode = TerminalMode {
        width: cols,
        ..*mode
    };
    let cmd = hud_session.map_or("build", |s| s.command.as_str());
    let branch = hud_session.and_then(|s| s.branch.as_deref());
    let profile = hud_session.and_then(|s| s.profile.as_deref());
    let free = hud_session.and_then(|s| s.free_bytes);
    let elapsed = hud_session.map_or(Duration::ZERO, |s| s.started.elapsed());
    let compiled = ProgressFeed::global().compiled_count();
    let banner = active_banner
        .as_ref()
        .map(|(n, d, dur)| (*n, d.as_deref(), *dur));
    let logs = ProgressFeed::global().recent_logs();
    if target.hud.live_session_active && target.hud.expanded {
        let frame = ExpandedLiveView {
            mode: rmode,
            cols,
            rows,
            frame: target.hud.frame,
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
            log_state: (target.hud.log_scroll, target.hud.follow_logs),
            layout_state: (
                target.hud.sidebar_open,
                target.hud.zoomed,
                target.hud.focus_logs,
                target.hud.step_scroll,
                target.hud.embedded_page,
            ),
        }
        .render();
        target.io.flush_screen(&frame);
        return;
    }
    let block = LiveBoxRenderer {
        mode: rmode,
        frame: target.hud.frame,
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
    if target.hud.live_session_active {
        target.io.flush_inline(&format!("{block}\n"));
    } else {
        target.io.draw_transient(&block);
    }
}

type LiveBanner = (&'static str, Option<String>, Duration);

#[derive(SystemParam)]
struct LiveTarget<'w> {
    hud: ResMut<'w, Hud>,
    io: TerminalIo<'w>,
    wake: Res<'w, JobWake>,
}

impl LiveTarget<'_> {
    fn resolve(
        &mut self,
        first_active_root: Option<Entity>,
        pending_locks_empty: bool,
        first_session: Option<Entity>,
    ) -> (Option<Entity>, Option<LiveBanner>) {
        let lock_info = self
            .hud
            .active_lock
            .as_ref()
            .map(|(_, target, started)| (CompactPath(target).fit(32), started.elapsed()));
        if let Some((compact, elapsed)) = lock_info {
            if !self.hud.live_session_active {
                self.io.start_ticker(self.wake.0.clone());
            }
            let detail = ProgressFeed::global().lock_holder().unwrap_or(compact);
            return (
                first_session,
                Some(("Waiting for target lock", Some(detail), elapsed)),
            );
        }
        if let Some((_, started)) = self.hud.bootstrap_compile {
            if !self.hud.live_session_active {
                self.io.start_ticker(self.wake.0.clone());
            }
            return (
                first_session,
                Some((
                    "Updating development CLI",
                    ProgressFeed::global().current(),
                    started.elapsed(),
                )),
            );
        }
        let Some(root) = first_active_root else {
            if self.hud.expanded && first_session.is_some() {
                return (first_session, None);
            }
            if !self.hud.live_session_active {
                if pending_locks_empty {
                    self.io.stop_ticker();
                }
                self.io.clear_transient();
            }
            return (None, None);
        };
        (Some(root), None)
    }
}

struct FirstActiveRoot(Option<Entity>);

impl From<&AllSteps<'_, '_>> for FirstActiveRoot {
    fn from(all_steps: &AllSteps<'_, '_>) -> Self {
        Self(all_steps.iter().find_map(
            |(_, name, parent, _, _, running, _, passthrough, _, timing)| {
                (name.is_some() && running && !passthrough && timing.is_some())
                    .then_some(parent.parent())
            },
        ))
    }
}

struct StepCounts((usize, usize));

impl From<(&AllSteps<'_, '_>, Entity)> for StepCounts {
    fn from((all_steps, root): (&AllSteps<'_, '_>, Entity)) -> Self {
        let mut done = 0usize;
        let mut total = 0usize;
        for (_, _, parent, _, _, _, completed, _, _, _) in all_steps {
            if parent.parent() == root {
                total += 1;
                if completed {
                    done += 1;
                }
            }
        }
        Self((done, total))
    }
}

struct OrderedLiveSteps(Vec<LiveStepRow>);

impl From<(&AllSteps<'_, '_>, Option<Entity>)> for OrderedLiveSteps {
    fn from((all_steps, root): (&AllSteps<'_, '_>, Option<Entity>)) -> Self {
        let Some(root) = root else {
            return Self(Vec::new());
        };
        let live_detail = ProgressFeed::global().current();
        let mut indegree: HashMap<Entity, usize> = HashMap::new();
        let mut dependents: HashMap<Entity, Vec<Entity>> = HashMap::new();
        let mut rows: HashMap<Entity, LiveStepRow> = HashMap::new();
        for (entity, name, parent, pred, preds, running, completed, _, state, timing) in all_steps {
            if parent.parent() != root {
                continue;
            }
            let (Some(name), Some(state)) = (name, state) else {
                continue;
            };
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
        Self(ordered)
    }
}
