use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::{CliInvocation, CliOutcome};

use crate::debug::jobs::{AcquireTarget, AcquiredLock};
use crate::environment::EnvVar;
use crate::policy::GIB;
use crate::repository::Checkout;
use crate::steps::StoragePreflightStep;
use crate::tooling::Compiling;
use crate::tooling::jobs::{Acquire as BootstrapAcquire, Lock as BootstrapLock};
use crate::tui_render::{BarRenderer, CompactPath, ProgressRenderer, TerminalMode};
use crate::tui_theme::Theme;
use crate::workspace::Dispatch;
use crate::{Accepted, Completed, Running, Settings, Step};

use super::progress_feed::{AnsiText, FEED};
use super::{
    ArtifactObserved, FailedDiagnostic, HeaderShown, Hud, HudSession, LockWaitTiming, Notice,
    NoticeTone, PassthroughStep, PresentSet, StepTiming, StoragePhase, StorageReported, TerminalIo,
    TuiEnvConfig,
};

const LOCK_WAIT_THRESHOLD: Duration = Duration::from_millis(150);

pub(super) struct HudProgressPlugin;

impl bevy_app::Plugin for HudProgressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, track_sessions.in_set(PresentSet::Session))
            .add_systems(
                Update,
                (observe_artifacts, present_storage, present_notices)
                    .chain()
                    .in_set(PresentSet::Events),
            )
            .add_systems(
                Update,
                (track_locks, track_bootstrap, track_steps)
                    .chain()
                    .in_set(PresentSet::Steps),
            );
    }
}

fn observe_artifacts(
    mut events: MessageReader<ArtifactObserved>,
    mut sessions: Query<&mut HudSession>,
) {
    for event in events.read() {
        if let Ok(mut session) = sessions.get_mut(event.root) {
            session.artifact = Some(event.path.clone());
            if event.commit.is_some() {
                session.commit = event.commit.clone();
            }
        }
    }
}

fn present_storage(
    mut reports: MessageReader<StorageReported>,
    mut sessions: Query<&mut HudSession>,
    preflight_steps: Query<&ChildOf, With<StoragePreflightStep>>,
    mode: Single<&TerminalMode>,
    mut output: TerminalIo,
) {
    for report in reports.read() {
        let free_label = format!("{:.1} GiB free", report.free_bytes as f64 / GIB as f64);
        let has_preflight = preflight_steps
            .iter()
            .any(|parent| parent.parent() == report.root);
        let (mut defer_check, mut duplicate, mut silent) = (false, false, false);
        if let Ok(mut session) = sessions.get_mut(report.root) {
            session.free_bytes = Some(report.free_bytes);
            silent = session.silent;
            match report.phase {
                StoragePhase::Check => {
                    if has_preflight {
                        session.pending_check_storage =
                            Some(format!("Build storage: {free_label}\n"));
                        defer_check = true;
                    } else {
                        duplicate = session.preflight_storage_reported;
                        session.preflight_storage_reported = true;
                    }
                }
                StoragePhase::Preflight => {
                    session.pending_check_storage = None;
                    duplicate = session.preflight_storage_reported;
                    session.preflight_storage_reported = true;
                }
                StoragePhase::CleanApplied => {
                    session.clean_applied = true;
                }
                _ => {}
            }
            session.last_step_detail = Some(match report.cache_bytes {
                Some(cache) => format!("{free_label}, {:.1} GiB caches", cache as f64 / GIB as f64),
                None => free_label.clone(),
            });
        }
        if mode.interactive && !silent {
            if let Some(warning) = &report.warning {
                let () = AnsiText(&format!("! {warning}")).into();
            }
            if matches!(
                report.phase,
                StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied
            ) && let Some(cache) = report.cache_bytes
            {
                let theme = Theme::from(**mode);
                let gauge = String::from(BarRenderer {
                    mode: **mode,
                    free_bytes: report.free_bytes,
                    cache_bytes: cache,
                    width: 16,
                });
                let (fg_g, fg_y, rst) = if theme.color {
                    (
                        theme.palette.green.to_string(),
                        theme.palette.gold.to_string(),
                        "\x1b[0m",
                    )
                } else {
                    (String::new(), String::new(), "")
                };
                output.write_stderr(&format!(
                    "  {gauge}  {fg_g}{:.1} GiB{rst} free · {fg_y}{:.1} GiB{rst} compile caches\n",
                    report.free_bytes as f64 / GIB as f64,
                    cache as f64 / GIB as f64,
                ));
            }
            continue;
        }
        match report.phase {
            StoragePhase::Check | StoragePhase::Preflight => {
                if !defer_check && !duplicate {
                    output.write_stdout(&format!("Build storage: {free_label}\n"));
                }
            }
            StoragePhase::Finish => {
                let profile = report.profile.as_deref().unwrap_or("dev");
                output.write_stdout(&format!(
                    "Build storage: {free_label} after {profile} build\n"
                ));
            }
            StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied => {
                let cache = report.cache_bytes.unwrap_or(0) as f64 / GIB as f64;
                output.write_stdout(&format!(
                    "Build storage: {free_label}, {cache:.1} GiB of compile caches\n"
                ));
            }
        }
        if let Some(warning) = &report.warning {
            output.write_stderr(&format!("{warning}\n"));
        }
    }
}

fn present_notices(
    mut notices: MessageReader<Notice>,
    sessions: Query<&HudSession>,
    mode: Single<&TerminalMode>,
    mut output: TerminalIo,
) {
    for notice in notices.read() {
        let silent = notice
            .root
            .and_then(|root| sessions.get(root).ok())
            .is_some_and(|session| session.silent);
        if mode.interactive && !silent {
            let () = AnsiText(&notice.text).into();
            continue;
        }
        match notice.tone {
            NoticeTone::Stdout => {
                output.write_stdout(&format!("{}\n", notice.text));
            }
            NoticeTone::Info | NoticeTone::Warning => {
                output.write_stderr(&format!("{}\n", notice.text));
            }
        }
    }
}

fn track_sessions(
    mut candidates: Query<
        (
            Entity,
            &CliInvocation,
            Option<&Dispatch>,
            Option<&Checkout>,
            Option<&Settings>,
            Has<Accepted>,
            Option<&mut HudSession>,
        ),
        Without<CliOutcome>,
    >,
    env_config: Res<TuiEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, checkout, settings, accepted, session) in &mut candidates {
        match session {
            None => {
                let created =
                    HudSession::from((invocation, dispatch.is_some(), env_config.header_shown));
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
                    && let Some(profile) = EnvVar::from((&settings.0, "VMUX_BUILD_PROFILE"))
                        .0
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
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut output: TerminalIo,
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
                output.start_ticker();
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
                output.start_ticker();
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
        let compact = format!("{:.32}", CompactPath(&target));
        let () = AnsiText(&format!("Lock acquired ({compact})")).into();
    }
}

fn track_bootstrap(
    compiling: Query<(Entity, Ref<Compiling>)>,
    failed: Query<(), With<FailedDiagnostic>>,
    mut sessions: Query<(Entity, &mut HudSession)>,
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut output: TerminalIo,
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
            let () = (&*FEED).into();
            FEED.quiet
                .store(!FEED.verbose.load(Ordering::Acquire), Ordering::Release);
        }
        hud.bootstrap_compile = Some((entity, state.0));
        output.start_ticker();
        return;
    }
    if let Some((_, _started)) = hud.bootstrap_compile.take() {
        let () = (&*FEED).into();
        if failed.is_empty() {
            let () = AnsiText("Updated development CLI").into();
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
    mut sessions: Query<&mut HudSession>,
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut output: TerminalIo,
    mut commands: Commands,
) {
    if !mode.interactive {
        return;
    }
    let mut step_counts: HashMap<Entity, (usize, usize)> = HashMap::new();
    for (_, _, parent, _, _, completed, _, _) in &steps {
        let entry = step_counts.entry(parent.parent()).or_default();
        entry.1 += 1;
        if completed {
            entry.0 += 1;
        }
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
            FEED.compiled.store(0, Ordering::Release);
            if let Ok(mut guard) = FEED.detail.lock() {
                *guard = None;
            }
            let () = AnsiText(&format!("▸ {}", name.as_str())).into();
            if passthrough {
                FEED.quiet.store(false, Ordering::Release);
                if hud.live_session_active {
                    output.deactivate();
                    hud.live_session_active = false;
                    hud.expanded = false;
                }
                output.stop_ticker();
                output.clear_transient();
                let (done, total) = step_counts.get(&parent.parent()).copied().unwrap_or((0, 0));
                let banner = ProgressRenderer::from((**mode, done, total, name.as_str())).0;
                output.write_stderr(&banner);
                hud.active_step = Some(entity);
                hud.active_passthrough = true;
            } else {
                FEED.quiet
                    .store(!FEED.verbose.load(Ordering::Acquire), Ordering::Release);
                hud.active_step = Some(entity);
                hud.active_passthrough = false;
                output.start_ticker();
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
                output.stop_ticker();
            }
            let _ = session.last_step_detail.take();
            if *state == OperationState::Failed {
                if hud.live_session_active {
                    output.deactivate();
                    hud.live_session_active = false;
                    hud.expanded = false;
                }
                let line = ProgressRenderer::from((**mode, name.as_str(), elapsed)).0;
                output.write_stderr(&line);
            }
        }
    }
}
