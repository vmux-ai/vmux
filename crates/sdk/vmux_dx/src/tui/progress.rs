use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_job::JobWake;

use crate::driver::debug::{AcquireTarget, AcquiredLock};
use crate::driver::tooling::{Acquire as BootstrapAcquire, Lock as BootstrapLock};
use crate::driver::tui::{LiveProgress, TerminalSession};
use crate::tui_render::TerminalMode;
use crate::{Completed, Step};

use super::{
    FailedDiagnostic, HeaderShown, Hud, HudSession, LockWaitTiming, PresentSet, RunningSteps,
    SessionCandidates, StepTiming,
};

const LOCK_WAIT_THRESHOLD: Duration = Duration::from_millis(150);

pub(super) struct HudProgressPlugin;

impl bevy_app::Plugin for HudProgressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, track_sessions.in_set(PresentSet::Session))
            .add_systems(
                Update,
                (track_locks, track_bootstrap, track_steps)
                    .chain()
                    .in_set(PresentSet::Steps),
            );
    }
}

fn track_sessions(mut candidates: SessionCandidates, mut commands: Commands) {
    for (entity, invocation, dispatch, checkout, settings, accepted, session) in &mut candidates {
        match session {
            None => {
                let created = HudSession::from_invocation(invocation, dispatch.is_some());
                let already_shown = created.header_shown;
                commands.entity(entity).insert(created);
                if already_shown {
                    commands.entity(entity).insert(HeaderShown);
                }
            }
            Some(mut session) => {
                if session.branch.is_none()
                    && let Some(checkout) = checkout
                    && let Some(name) = checkout.root.file_name().and_then(|v| v.to_str())
                {
                    session.branch = Some(name.to_owned());
                }
                if let Some(settings) = settings
                    && let Some(profile) = settings
                        .0
                        .get("VMUX_BUILD_PROFILE")
                        .and_then(|value| value.to_str())
                {
                    session.profile = Some(profile.to_owned());
                }
                if accepted && !session.header_shown {
                    session.header_shown = true;
                    commands.entity(entity).insert(HeaderShown);
                }
            }
        }
    }
}

type BootstrapLockWaiters<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BootstrapAcquire,
        Option<&'static mut LockWaitTiming>,
    ),
    (Without<BootstrapLock>, Without<AcquireTarget>),
>;

type TargetLockWaiters<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static AcquireTarget,
        Option<&'static mut LockWaitTiming>,
    ),
    (Without<AcquiredLock>, Without<BootstrapAcquire>),
>;

#[allow(clippy::too_many_arguments)]
fn track_locks(
    mut bootstrap_locks: BootstrapLockWaiters,
    mut target_locks: TargetLockWaiters,
    mut sessions: Query<(Entity, &mut HudSession)>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if !mode.interactive {
        return;
    }
    let mut current: Option<(Entity, PathBuf, Instant)> = None;
    for (entity, job, timing) in &mut bootstrap_locks {
        match timing {
            None => {
                commands.entity(entity).insert(LockWaitTiming {
                    started: Instant::now(),
                    announced: false,
                });
                crate::driver::tui::LiveWriterMut(&mut hud.writer).start_ticker(wake.0.clone());
            }
            Some(mut timing) => {
                if timing.started.elapsed() >= LOCK_WAIT_THRESHOLD {
                    timing.announced = true;
                    current = Some((entity, job.target.clone(), timing.started));
                }
            }
        }
    }
    for (entity, job, timing) in &mut target_locks {
        match timing {
            None => {
                commands.entity(entity).insert(LockWaitTiming {
                    started: Instant::now(),
                    announced: false,
                });
                crate::driver::tui::LiveWriterMut(&mut hud.writer).start_ticker(wake.0.clone());
            }
            Some(mut timing) => {
                if timing.started.elapsed() >= LOCK_WAIT_THRESHOLD {
                    timing.announced = true;
                    if current.is_none() {
                        current = Some((entity, job.target.clone(), timing.started));
                    }
                }
            }
        }
    }
    if let Some((entity, target, started)) = current {
        for (root, mut session) in &mut sessions {
            if !session.header_shown {
                session.header_shown = true;
                commands.entity(root).insert(HeaderShown);
            }
        }
        hud.active_lock = Some((entity, target, started));
        return;
    }
    if let Some((prev_entity, target, _started)) = hud.active_lock.take()
        && !bootstrap_locks.contains(prev_entity)
        && !target_locks.contains(prev_entity)
    {
        let compact = crate::tui_render::CompactPath(&target).fit(32);
        LiveProgress::push_recent_log(&format!("Lock acquired ({compact})"));
    }
}

fn track_bootstrap(
    compiling: Query<(Entity, Ref<crate::tooling::Compiling>)>,
    failed: Query<(), With<FailedDiagnostic>>,
    mut sessions: Query<(Entity, &mut HudSession)>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if !mode.interactive {
        for (_, state) in &compiling {
            if state.is_added() {
                crate::driver::tui::LiveWriterMut(&mut hud.writer)
                    .write_stderr("Updating the development CLI for the selected checkout\n");
            }
        }
        return;
    }
    if let Some((entity, state)) = compiling.iter().next() {
        for (root, mut session) in &mut sessions {
            if !session.header_shown {
                session.header_shown = true;
                commands.entity(root).insert(HeaderShown);
            }
        }
        if hud.bootstrap_compile.is_none() {
            LiveProgress::clear();
            LiveProgress::set_quiet(true);
        }
        hud.bootstrap_compile = Some((entity, state.0));
        crate::driver::tui::LiveWriterMut(&mut hud.writer).start_ticker(wake.0.clone());
        return;
    }
    if let Some((_, _started)) = hud.bootstrap_compile.take() {
        LiveProgress::clear();
        if failed.is_empty() {
            LiveProgress::push_recent_log("Updated development CLI");
        }
    }
}

#[derive(SystemParam)]
pub(super) struct StepCounter<'w, 's> {
    all: Query<'w, 's, &'static ChildOf, With<Step>>,
    done: Query<'w, 's, &'static ChildOf, (With<Step>, With<Completed>)>,
}

impl StepCounter<'_, '_> {
    pub(super) fn counts(&self, root: Entity) -> (usize, usize) {
        let mut total = 0usize;
        for parent in &self.all {
            if parent.parent() == root {
                total += 1;
            }
        }
        let mut done = 0usize;
        for parent in &self.done {
            if parent.parent() == root {
                done += 1;
            }
        }
        (done, total)
    }
}

#[allow(clippy::too_many_arguments)]
fn track_steps(
    mut steps: RunningSteps,
    counter: StepCounter,
    mut sessions: Query<&mut HudSession>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut terminal: ResMut<TerminalSession>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if !mode.interactive {
        return;
    }
    for (entity, name, parent, passthrough, running, completed, state, timing) in &mut steps {
        let Ok(mut session) = sessions.get_mut(parent.parent()) else {
            continue;
        };
        if session.silent {
            continue;
        }
        if running && timing.is_none() {
            let started = Instant::now();
            LiveProgress::clear_step();
            LiveProgress::push_recent_log(&format!("▸ {}", name.as_str()));
            if passthrough {
                LiveProgress::set_quiet(false);
                if hud.live_session_active {
                    crate::driver::tui::TerminalSessionMut(&mut terminal).deactivate();
                    hud.live_session_active = false;
                    hud.expanded = false;
                }
                crate::driver::tui::LiveWriterMut(&mut hud.writer).stop_ticker();
                crate::driver::tui::LiveWriterMut(&mut hud.writer).clear_transient();
                let (done, total) = counter.counts(parent.parent());
                let banner = crate::tui_render::ProgressRenderer(*mode).step_banner(
                    done,
                    total,
                    name.as_str(),
                );
                crate::driver::tui::LiveWriterMut(&mut hud.writer).write_block(&banner);
                hud.active_step = Some(entity);
                hud.active_passthrough = true;
            } else {
                LiveProgress::set_quiet(true);
                hud.active_step = Some(entity);
                hud.active_passthrough = false;
                crate::driver::tui::LiveWriterMut(&mut hud.writer).start_ticker(wake.0.clone());
            }
            commands.entity(entity).insert(StepTiming {
                started,
                finished: None,
                announced: true,
                reported_done: false,
            });
            continue;
        }
        if completed
            && let Some(mut timing) = timing
            && timing.announced
            && !timing.reported_done
        {
            timing.reported_done = true;
            let elapsed = timing.started.elapsed();
            timing.finished = Some(elapsed);
            if hud.active_step == Some(entity) {
                hud.active_step = None;
                hud.active_passthrough = false;
                crate::driver::tui::LiveWriterMut(&mut hud.writer).stop_ticker();
            }
            let _ = session.last_step_detail.take();
            if *state == OperationState::Failed {
                if hud.live_session_active {
                    crate::driver::tui::TerminalSessionMut(&mut terminal).deactivate();
                    hud.live_session_active = false;
                    hud.expanded = false;
                }
                let line = crate::tui_render::ProgressRenderer(*mode)
                    .step_fail_line(name.as_str(), elapsed);
                crate::driver::tui::LiveWriterMut(&mut hud.writer).write_block(&line);
            }
        }
    }
}
