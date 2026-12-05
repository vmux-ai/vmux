use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_job::JobWake;

use crate::driver::debug::{AcquireTarget, AcquiredLock};
use crate::driver::tooling::{Acquire as BootstrapAcquire, Lock as BootstrapLock};
use crate::driver::tui::LiveProgress;
use crate::tui_render::TerminalMode;
use crate::tui_render::progress::render_live_box;
use crate::{Artifact, Completed, Running, Step};

use super::{
    FailedDiagnostic, HeaderShown, Hud, HudSession, LockWaitTiming, PassthroughStep, PresentSet,
    ResultOperations, ResultPresented, RunningSteps, SessionCandidates, StepTiming,
};

const LOCK_WAIT_THRESHOLD: Duration = Duration::from_millis(150);

pub(super) struct HudProgressPlugin;

impl bevy_app::Plugin for HudProgressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, track_sessions.in_set(PresentSet::Session))
            .add_systems(
                Update,
                (
                    track_locks,
                    track_bootstrap,
                    track_steps,
                    animate,
                    present_results,
                )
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
                hud.writer.start_ticker(wake.0.clone());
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
                hud.writer.start_ticker(wake.0.clone());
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
    if let Some((prev_entity, target, started)) = hud.active_lock.take()
        && !bootstrap_locks.contains(prev_entity)
        && !target_locks.contains(prev_entity)
    {
        let compact = TerminalMode::compact_path(&target, 32);
        LiveProgress::push_recent_log(&format!("Lock acquired ({compact})"));
        for (_, mut session) in &mut sessions {
            if session.recent_done.len() >= 4 {
                session.recent_done.remove(0);
            }
            session
                .recent_done
                .push(("Target lock".to_string(), started.elapsed()));
        }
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
                hud.writer
                    .write_stderr("Updating the development CLI for the selected checkout\n");
            }
        }
        return;
    }
    if let Some((entity, state)) = compiling.iter().next() {
        for (root, mut session) in &mut sessions {
            if session.ensure_header(*mode, &mut hud) {
                commands.entity(root).insert(HeaderShown);
            }
        }
        if hud.bootstrap_compile.is_none() {
            LiveProgress::clear();
            LiveProgress::set_quiet(true);
        }
        hud.bootstrap_compile = Some((entity, state.0));
        hud.writer.start_ticker(wake.0.clone());
        return;
    }
    if let Some((_, started)) = hud.bootstrap_compile.take() {
        LiveProgress::clear();
        if failed.is_empty() {
            let line = mode.step_done_line("Updated development CLI", None, started.elapsed());
            hud.writer.write_block(&line);
        }
    }
}

#[derive(SystemParam)]
struct StepCounter<'w, 's> {
    all: Query<'w, 's, &'static ChildOf, With<Step>>,
    done: Query<'w, 's, &'static ChildOf, (With<Step>, With<Completed>)>,
}

impl StepCounter<'_, '_> {
    fn counts(&self, root: Entity) -> (usize, usize) {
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

fn track_steps(
    mut steps: RunningSteps,
    counter: StepCounter,
    mut sessions: Query<&mut HudSession>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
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
            LiveProgress::clear();
            if passthrough {
                LiveProgress::set_quiet(false);
                hud.writer.stop_ticker();
                hud.writer.clear_transient();
                let (done, total) = counter.counts(parent.parent());
                let banner = mode.step_banner(done, total, name.as_str());
                hud.writer.write_block(&banner);
                hud.active_step = Some(entity);
                hud.active_passthrough = true;
            } else {
                LiveProgress::set_quiet(true);
                hud.active_step = Some(entity);
                hud.active_passthrough = false;
                hud.writer.start_ticker(wake.0.clone());
            }
            commands.entity(entity).insert(StepTiming {
                started,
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
            if hud.active_step == Some(entity) {
                hud.active_step = None;
                hud.active_passthrough = false;
                hud.writer.stop_ticker();
            }
            let _ = session.last_step_detail.take();
            if *state == OperationState::Failed {
                let line = mode.step_fail_line(name.as_str(), elapsed);
                hud.writer.write_block(&line);
            } else {
                if session.recent_done.len() >= 4 {
                    session.recent_done.remove(0);
                }
                session
                    .recent_done
                    .push((name.as_str().to_string(), elapsed));
            }
        }
    }
}

type ActiveSteps<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Name, &'static ChildOf, &'static StepTiming),
    (With<Step>, With<Running>, Without<PassthroughStep>),
>;

fn animate(
    steps: ActiveSteps,
    counter: StepCounter,
    pending_locks: Query<(), With<LockWaitTiming>>,
    sessions: Query<&HudSession>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    wake: Res<JobWake>,
) {
    if !mode.interactive || hud.active_passthrough {
        return;
    }
    if hud.last_tick.elapsed() >= Duration::from_millis(80) {
        hud.frame = hud.frame.wrapping_add(1);
        hud.last_tick = Instant::now();
    }
    let (step_name, step_elapsed, done, total, detail, session_opt) =
        if let Some((compact, elapsed)) = hud
            .active_lock
            .as_ref()
            .map(|(_, target, started)| (TerminalMode::compact_path(target, 32), started.elapsed()))
        {
            hud.writer.start_ticker(wake.0.clone());
            let detail = LiveProgress::lock_holder().unwrap_or(compact);
            (
                "Waiting for target lock".to_string(),
                elapsed,
                0,
                0,
                Some(detail),
                sessions.iter().next(),
            )
        } else if let Some((_, started)) = hud.bootstrap_compile {
            hud.writer.start_ticker(wake.0.clone());
            (
                "Updating development CLI".to_string(),
                started.elapsed(),
                0,
                0,
                LiveProgress::current(),
                sessions.iter().next(),
            )
        } else {
            let Some((_, name, parent, timing)) = steps.iter().next() else {
                if pending_locks.is_empty() {
                    hud.writer.stop_ticker();
                }
                hud.writer.clear_transient();
                return;
            };
            let Ok(session) = sessions.get(parent.parent()) else {
                return;
            };
            if session.silent {
                return;
            }
            let (done, total) = counter.counts(parent.parent());
            let detail = LiveProgress::current().or_else(|| session.last_step_detail.clone());
            (
                name.as_str().to_string(),
                timing.started.elapsed(),
                done,
                total,
                detail,
                Some(session),
            )
        };
    let command = session_opt.map_or("build", |s| s.command.as_str());
    let branch = session_opt.and_then(|s| s.branch.as_deref());
    let profile = session_opt.and_then(|s| s.profile.as_deref());
    let free = session_opt.and_then(|s| s.free_bytes);
    let session_elapsed = session_opt.map_or(step_elapsed, |s| s.started.elapsed());
    let recent_done = session_opt.map_or(&[][..], |s| s.recent_done.as_slice());
    let logs = LiveProgress::recent_logs();
    let block = render_live_box(
        *mode,
        hud.frame,
        command,
        branch,
        profile,
        free,
        session_elapsed,
        done,
        total,
        LiveProgress::compiled_count(),
        &step_name,
        step_elapsed,
        detail.as_deref(),
        recent_done,
        &logs,
    );
    hud.writer.draw_transient(&block);
}

fn present_results(
    mut results: ResultOperations,
    artifacts: Query<&Artifact, With<vmux_ecs::Ready>>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut commands: Commands,
) {
    for (entity, mut result, session, diagnostic, children) in &mut results {
        LiveProgress::set_quiet(false);
        LiveProgress::clear();
        hud.writer.stop_ticker();
        hud.writer.clear_transient();
        commands.entity(entity).insert(ResultPresented);
        let silent = session.is_some_and(|session| session.silent);
        let mut ready_artifacts = Vec::new();
        if let Some(children) = children {
            for child in children.iter() {
                if let Ok(artifact) = artifacts.get(child) {
                    ready_artifacts.push(artifact.0.clone());
                }
            }
        }
        if !mode.interactive || silent {
            if let Some(session) = session
                && let Some(line) = &session.pending_check_storage
            {
                hud.writer.write_stdout(line);
            }
            match &result.0 {
                Ok(0) => {
                    for path in &ready_artifacts {
                        hud.writer
                            .write_stdout(&format!("Ready artifact: {}\n", path.display()));
                    }
                }
                Ok(_) => {
                    if let Some(diagnostic) = diagnostic {
                        hud.writer
                            .write_stderr(&format!("vmux: {}\n", diagnostic.0));
                    }
                }
                Err(_) => {}
            }
            continue;
        }
        match &result.0 {
            Ok(0) => {
                if let Some(session) = session
                    && session.header_shown
                {
                    let artifact = ready_artifacts
                        .last()
                        .or(session.artifact.as_ref())
                        .map(PathBuf::as_path);
                    let summary_command =
                        if session.command == "cache clean" && !session.clean_applied {
                            "cache clean preview"
                        } else {
                            session.command.as_str()
                        };
                    let card = mode.summary_card(
                        summary_command,
                        (session.branch.as_deref(), session.commit.as_deref()),
                        session.profile.as_deref(),
                        artifact,
                        session.free_bytes,
                        session.started.elapsed(),
                    );
                    hud.writer.write_block(&card);
                }
            }
            Ok(_) => {
                if let Some(diagnostic) = diagnostic {
                    let hint = TerminalMode::recovery_hint(&diagnostic.0);
                    let card = mode.error_card(&diagnostic.0, hint);
                    hud.writer.write_block(&card);
                }
            }
            Err(error) => {
                let hint = TerminalMode::recovery_hint(error);
                let card = mode.error_card(error, hint);
                hud.writer.write_block(&card);
                result.0 = Ok(1);
            }
        }
    }
}
