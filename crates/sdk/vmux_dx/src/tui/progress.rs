use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_job::JobWake;

use crate::debug::jobs::{AcquireTarget, AcquiredLock};
use crate::repository::Checkout;
use crate::tooling::jobs::{Acquire as BootstrapAcquire, Lock as BootstrapLock};
use crate::tui_render::TerminalMode;
use crate::{Accepted, Completed, Running, Settings, Step};

use super::progress_feed::ProgressFeed;

use super::{
    FailedDiagnostic, HeaderShown, Hud, HudSession, LockWaitTiming, PassthroughStep, PresentSet,
    StepTiming, TerminalIo, TuiEnvConfig,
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

fn track_sessions(
    mut candidates: Query<
        (
            Entity,
            &CliInvocation,
            Option<&crate::workspace::Dispatch>,
            Option<&Checkout>,
            Option<&Settings>,
            Has<Accepted>,
            Option<&mut HudSession>,
        ),
        Without<CliResult>,
    >,
    env_config: Res<TuiEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, checkout, settings, accepted, session) in &mut candidates {
        match session {
            None => {
                let created = HudSession::from_invocation(
                    invocation,
                    dispatch.is_some(),
                    env_config.header_shown,
                );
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

fn track_locks(
    mut bootstrap_locks: Query<
        (Entity, &BootstrapAcquire, Option<&mut LockWaitTiming>),
        (Without<BootstrapLock>, Without<AcquireTarget>),
    >,
    mut target_locks: Query<
        (Entity, &AcquireTarget, Option<&mut LockWaitTiming>),
        (Without<AcquiredLock>, Without<BootstrapAcquire>),
    >,
    mut sessions: Query<(Entity, &mut HudSession)>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut output: TerminalIo,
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
                output.start_ticker(wake.0.clone());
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
                output.start_ticker(wake.0.clone());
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
        ProgressFeed::global().push_recent_log(&format!("Lock acquired ({compact})"));
    }
}

fn track_bootstrap(
    compiling: Query<(Entity, Ref<crate::tooling::Compiling>)>,
    failed: Query<(), With<FailedDiagnostic>>,
    mut sessions: Query<(Entity, &mut HudSession)>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut output: TerminalIo,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if !mode.interactive {
        for (_, state) in &compiling {
            if state.is_added() {
                output.write_stderr("Updating the development CLI for the selected checkout\n");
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
            ProgressFeed::global().clear();
            ProgressFeed::global().set_quiet(true);
        }
        hud.bootstrap_compile = Some((entity, state.0));
        output.start_ticker(wake.0.clone());
        return;
    }
    if let Some((_, _started)) = hud.bootstrap_compile.take() {
        ProgressFeed::global().clear();
        if failed.is_empty() {
            ProgressFeed::global().push_recent_log("Updated development CLI");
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

#[derive(SystemParam)]
struct StepHud<'w> {
    mode: Res<'w, TerminalMode>,
    hud: ResMut<'w, Hud>,
    output: TerminalIo<'w>,
}

impl StepHud<'_> {
    fn deactivate_live(&mut self) {
        if self.hud.live_session_active {
            self.output.deactivate();
            self.hud.live_session_active = false;
            self.hud.expanded = false;
        }
    }
}

fn track_steps(
    mut steps: Query<
        (
            Entity,
            &Name,
            &ChildOf,
            Has<PassthroughStep>,
            Has<Running>,
            Has<Completed>,
            &OperationState,
            Option<&mut StepTiming>,
        ),
        With<Step>,
    >,
    counter: StepCounter,
    mut sessions: Query<&mut HudSession>,
    mut display: StepHud,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    if !display.mode.interactive {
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
            ProgressFeed::global().clear_step();
            ProgressFeed::global().push_recent_log(&format!("▸ {}", name.as_str()));
            if passthrough {
                ProgressFeed::global().set_quiet(false);
                display.deactivate_live();
                display.output.stop_ticker();
                display.output.clear_transient();
                let (done, total) = counter.counts(parent.parent());
                let banner = crate::tui_render::ProgressRenderer(*display.mode).step_banner(
                    done,
                    total,
                    name.as_str(),
                );
                display.output.write_stderr(&banner);
                display.hud.active_step = Some(entity);
                display.hud.active_passthrough = true;
            } else {
                ProgressFeed::global().set_quiet(true);
                display.hud.active_step = Some(entity);
                display.hud.active_passthrough = false;
                display.output.start_ticker(wake.0.clone());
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
            if display.hud.active_step == Some(entity) {
                display.hud.active_step = None;
                display.hud.active_passthrough = false;
                display.output.stop_ticker();
            }
            let _ = session.last_step_detail.take();
            if *state == OperationState::Failed {
                display.deactivate_live();
                let line = crate::tui_render::ProgressRenderer(*display.mode)
                    .step_fail_line(name.as_str(), elapsed);
                display.output.write_stderr(&line);
            }
        }
    }
}
