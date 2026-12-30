use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

use crate::tui_render::live_expanded::ExpandedLiveView;
use crate::tui_render::progress::{LiveBoxRenderer, LiveStepRow, LiveStepState};
use crate::tui_render::{CleanPrompt, Cockpit, CockpitInput, CompactPath, TerminalMode};
use crate::{Completed, Predecessor, Predecessors, Running, Step};

use super::progress_feed::{CurrentDetail, LockHolder, ProgressFeed};
use super::{Hud, HudSession, LockWaitTiming, PassthroughStep, PresentSet, StepTiming, TerminalIo};

pub(super) struct HudLivePlugin;

impl bevy_app::Plugin for HudLivePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (poll_input, render_expanded, render_inline)
                .chain()
                .in_set(PresentSet::Live),
        );
    }
}

#[derive(QueryData)]
struct StepRow {
    entity: Entity,
    name: Option<&'static Name>,
    parent: &'static ChildOf,
    predecessor: Option<&'static Predecessor>,
    predecessors: Option<&'static Predecessors>,
    running: Has<Running>,
    completed: Has<Completed>,
    passthrough: Has<PassthroughStep>,
    state: Option<&'static OperationState>,
    timing: Option<&'static StepTiming>,
}

fn poll_input(
    steps: Query<
        (&ChildOf, Has<Running>, Has<StepTiming>, Has<Completed>),
        (With<Step>, Without<PassthroughStep>),
    >,
    modals: Query<(), Or<(With<Cockpit>, With<CleanPrompt>)>>,
    sessions: Query<(Entity, &HudSession), Without<CliOutcome>>,
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut io: TerminalIo,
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
    let has_live = !hud.active_passthrough
        && (hud.active_lock.is_some()
            || hud.bootstrap_compile.is_some()
            || active_root.is_some()
            || (hud.expanded && !sessions.is_empty()));
    let silent = active_root
        .and_then(|root| sessions.get(root).ok())
        .or_else(|| sessions.iter().next())
        .is_some_and(|(_, s)| s.silent);
    if !has_live || silent {
        if hud.live_session_active {
            io.deactivate();
            (hud.live_session_active, hud.expanded) = (false, false);
        }
        return;
    }
    if cfg!(test) {
        return;
    }
    if io.ensure_active(hud.expanded).is_err() {
        hud.live_session_active = false;
        hud.expanded = false;
        return;
    }
    io.stop_ticker();
    hud.live_session_active = true;
    let Ok(polled) = io.poll_keys() else {
        return;
    };
    if polled.is_empty() {
        return;
    }
    let visible = usize::from(crate::platform::TerminalSize::from(()).0.1)
        .saturating_sub(6)
        .max(1);
    let max_scroll = Vec::<String>::from(ProgressFeed::global())
        .len()
        .saturating_sub(visible);
    for input in polled {
        if let Some(alt_screen) = LiveKeyController::from((max_scroll, input, &mut **hud)).0 {
            let _ = io.ensure_active(alt_screen);
        }
    }
}

#[derive(Clone, Copy)]
struct LiveKeyController(Option<bool>);

impl From<(usize, CockpitInput, &mut Hud)> for LiveKeyController {
    fn from((max_scroll, input, hud): (usize, CockpitInput, &mut Hud)) -> Self {
        match input {
            CockpitInput::ToggleExpand => {
                hud.expanded = !hud.expanded;
                if hud.expanded {
                    hud.follow_logs = true;
                }
                return Self(Some(hud.expanded));
            }
            CockpitInput::Escape if hud.expanded => {
                hud.expanded = false;
                return Self(Some(false));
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
                        hud.log_scroll = max_scroll;
                    }
                    hud.log_scroll = hud.log_scroll.saturating_sub(1);
                } else {
                    hud.step_scroll = hud.step_scroll.saturating_sub(1);
                }
            }
            CockpitInput::Down if hud.expanded => {
                if hud.focus_logs && !hud.follow_logs {
                    hud.log_scroll = (hud.log_scroll + 1).min(max_scroll);
                    if hud.log_scroll >= max_scroll {
                        hud.follow_logs = true;
                    }
                } else if !hud.focus_logs {
                    hud.step_scroll = hud.step_scroll.saturating_add(1);
                }
            }
            CockpitInput::ToggleFollow if hud.expanded => {
                hud.follow_logs = !hud.follow_logs;
                if !hud.follow_logs {
                    hud.log_scroll = max_scroll;
                }
            }
            CockpitInput::Interrupt => {
                let _ = crate::platform::SignalInterruptRequested::from(());
            }
            _ => {}
        }
        Self(None)
    }
}

fn render_expanded(
    all_steps: Query<StepRow, With<Step>>,
    modals: Query<(), Or<(With<Cockpit>, With<CleanPrompt>)>>,
    sessions: Query<(Entity, &HudSession)>,
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut io: TerminalIo,
) {
    if !mode.interactive
        || hud.active_passthrough
        || !modals.is_empty()
        || !(hud.live_session_active && hud.expanded)
    {
        return;
    }
    let now = Instant::now();
    if now.saturating_duration_since(hud.last_tick) >= Duration::from_millis(150) {
        hud.frame = hud.frame.wrapping_add(1);
        hud.last_tick = now;
    }
    let first_session = sessions.iter().next().map(|(entity, _)| entity);
    let (root_opt, active_banner): (
        Option<Entity>,
        Option<(&'static str, Option<String>, Duration)>,
    ) = if let Some((_, target, started)) = hud.active_lock.as_ref() {
        let detail = LockHolder::from(ProgressFeed::global())
            .0
            .unwrap_or_else(|| CompactPath(target).fit(32));
        (
            first_session,
            Some((
                "Waiting for target lock",
                Some(detail),
                now.saturating_duration_since(*started),
            )),
        )
    } else if let Some((_, started)) = hud.bootstrap_compile {
        (
            first_session,
            Some((
                "Updating development CLI",
                CurrentDetail::from(ProgressFeed::global()).0,
                now.saturating_duration_since(started),
            )),
        )
    } else if let Some(root) = FirstActiveRoot::from(&all_steps).0 {
        (Some(root), None)
    } else if first_session.is_some() {
        (first_session, None)
    } else {
        return;
    };
    let hud_session = root_opt.and_then(|root| sessions.get(root).ok().map(|(_, s)| s));
    if hud_session.is_some_and(|s| s.silent) {
        return;
    }
    let (completed, total) = root_opt.map_or((0, 0), |root| StepCounts::from((&all_steps, root)).0);
    let steps = OrderedLiveSteps::from((&all_steps, root_opt)).0;
    let (cols, rows) = crate::platform::TerminalSize::from(()).0;
    let logs = Vec::<String>::from(ProgressFeed::global());
    let frame = ExpandedLiveView {
        mode: TerminalMode {
            width: cols,
            ..**mode
        },
        cols,
        rows,
        frame: hud.frame,
        command: hud_session.map_or("build", |s| s.command.as_str()),
        branch: hud_session.and_then(|s| s.branch.as_deref()),
        profile: hud_session.and_then(|s| s.profile.as_deref()),
        free_bytes: hud_session.and_then(|s| s.free_bytes),
        session_elapsed: hud_session
            .map_or(Duration::ZERO, |s| now.saturating_duration_since(s.started)),
        completed,
        total,
        compiled_crates: u32::from(ProgressFeed::global()),
        active_banner: active_banner
            .as_ref()
            .map(|(n, d, dur)| (*n, d.as_deref(), *dur)),
        steps: &steps,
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
    io.flush_screen(&frame);
}

fn render_inline(
    all_steps: Query<StepRow, With<Step>>,
    pending_locks: Query<(), With<LockWaitTiming>>,
    modals: Query<(), Or<(With<Cockpit>, With<CleanPrompt>)>>,
    sessions: Query<(Entity, &HudSession)>,
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut io: TerminalIo,
) {
    if !mode.interactive
        || hud.active_passthrough
        || !modals.is_empty()
        || (hud.live_session_active && hud.expanded)
    {
        return;
    }
    let now = Instant::now();
    if now.saturating_duration_since(hud.last_tick) >= Duration::from_millis(150) {
        hud.frame = hud.frame.wrapping_add(1);
        hud.last_tick = now;
    }
    let first_session = sessions.iter().next().map(|(entity, _)| entity);
    let (root_opt, active_banner): (
        Option<Entity>,
        Option<(&'static str, Option<String>, Duration)>,
    ) = if let Some((_, target, started)) = hud.active_lock.as_ref() {
        if !hud.live_session_active {
            io.start_ticker();
        }
        let detail = LockHolder::from(ProgressFeed::global())
            .0
            .unwrap_or_else(|| CompactPath(target).fit(32));
        (
            first_session,
            Some((
                "Waiting for target lock",
                Some(detail),
                now.saturating_duration_since(*started),
            )),
        )
    } else if let Some((_, started)) = hud.bootstrap_compile {
        if !hud.live_session_active {
            io.start_ticker();
        }
        (
            first_session,
            Some((
                "Updating development CLI",
                CurrentDetail::from(ProgressFeed::global()).0,
                now.saturating_duration_since(started),
            )),
        )
    } else if let Some(root) = FirstActiveRoot::from(&all_steps).0 {
        (Some(root), None)
    } else if hud.expanded && first_session.is_some() {
        (first_session, None)
    } else {
        if !hud.live_session_active {
            if pending_locks.is_empty() {
                io.stop_ticker();
            }
            io.clear_transient();
        }
        return;
    };
    let hud_session = root_opt.and_then(|root| sessions.get(root).ok().map(|(_, s)| s));
    if hud_session.is_some_and(|s| s.silent) {
        return;
    }
    let (completed, total) = root_opt.map_or((0, 0), |root| StepCounts::from((&all_steps, root)).0);
    let steps = OrderedLiveSteps::from((&all_steps, root_opt)).0;
    let (cols, _) = crate::platform::TerminalSize::from(()).0;
    let logs = Vec::<String>::from(ProgressFeed::global());
    let block = LiveBoxRenderer {
        mode: TerminalMode {
            width: cols,
            ..**mode
        },
        frame: hud.frame,
        command: hud_session.map_or("build", |s| s.command.as_str()),
        branch: hud_session.and_then(|s| s.branch.as_deref()),
        profile: hud_session.and_then(|s| s.profile.as_deref()),
        free_bytes: hud_session.and_then(|s| s.free_bytes),
        session_elapsed: hud_session
            .map_or(Duration::ZERO, |s| now.saturating_duration_since(s.started)),
        completed,
        total,
        compiled_crates: u32::from(ProgressFeed::global()),
        active_banner: active_banner
            .as_ref()
            .map(|(n, d, dur)| (*n, d.as_deref(), *dur)),
        steps: &steps,
        recent_logs: &logs,
    }
    .render();
    if hud.live_session_active {
        io.flush_inline(&format!("{block}\n"));
    } else {
        io.draw_transient(&block);
    }
}

struct FirstActiveRoot(Option<Entity>);

impl From<&Query<'_, '_, StepRow, With<Step>>> for FirstActiveRoot {
    fn from(all_steps: &Query<'_, '_, StepRow, With<Step>>) -> Self {
        Self(all_steps.iter().find_map(|row| {
            (row.name.is_some() && row.running && !row.passthrough && row.timing.is_some())
                .then_some(row.parent.parent())
        }))
    }
}

struct StepCounts((usize, usize));

impl From<(&Query<'_, '_, StepRow, With<Step>>, Entity)> for StepCounts {
    fn from((all_steps, root): (&Query<'_, '_, StepRow, With<Step>>, Entity)) -> Self {
        let mut done = 0usize;
        let mut total = 0usize;
        for row in all_steps {
            if row.parent.parent() == root {
                total += 1;
                if row.completed {
                    done += 1;
                }
            }
        }
        Self((done, total))
    }
}

struct OrderedLiveSteps(Vec<LiveStepRow>);

impl From<(&Query<'_, '_, StepRow, With<Step>>, Option<Entity>)> for OrderedLiveSteps {
    fn from((all_steps, root): (&Query<'_, '_, StepRow, With<Step>>, Option<Entity>)) -> Self {
        let Some(root) = root else {
            return Self(Vec::new());
        };
        let live_detail = CurrentDetail::from(ProgressFeed::global()).0;
        let mut indegree: HashMap<Entity, usize> = HashMap::new();
        let mut dependents: HashMap<Entity, Vec<Entity>> = HashMap::new();
        let mut rows: HashMap<Entity, LiveStepRow> = HashMap::new();
        for row in all_steps {
            if row.parent.parent() != root {
                continue;
            }
            let (Some(name), Some(state)) = (row.name, row.state) else {
                continue;
            };
            let st = match (*state == OperationState::Failed, row.completed, row.running) {
                (true, _, _) => LiveStepState::Failed,
                (_, true, _) => LiveStepState::Done,
                (_, _, true) => LiveStepState::Running,
                _ => LiveStepState::Pending,
            };
            let dur = row
                .timing
                .map(|t| t.finished.unwrap_or_else(|| t.started.elapsed()));
            let detail = row.running.then(|| live_detail.clone()).flatten();
            let mut count = 0usize;
            for dep in row.predecessor.map(|p| p.0).into_iter().chain(
                row.predecessors
                    .into_iter()
                    .flat_map(|ps| ps.0.iter().copied()),
            ) {
                dependents.entry(dep).or_default().push(row.entity);
                count += 1;
            }
            indegree.insert(row.entity, count);
            rows.insert(row.entity, (name.as_str().to_string(), st, dur, detail));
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
