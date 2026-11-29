use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_job::JobWake;

use crate::policy::GIB;
use crate::tui_render::{NoticeStyle, TerminalMode};
use crate::{Artifact, Completed, Running, Step};

use super::{
    ArtifactObserved, Hud, HudSession, Notice, NoticeTone, PassthroughStep, ResultOperations,
    ResultPresented, RunningSteps, SessionCandidates, StepTiming, StoragePhase, StorageReported,
    TuiSet,
};

pub(super) struct HudProgressPlugin;

impl bevy_app::Plugin for HudProgressPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                track_sessions,
                observe_artifacts,
                present_storage,
                present_notices,
                track_steps,
                animate,
                present_results,
            )
                .chain()
                .in_set(TuiSet::Present),
        );
    }
}

fn track_sessions(
    mut candidates: SessionCandidates,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, checkout, settings, accepted, session) in &mut candidates {
        match session {
            None => {
                let created = HudSession::from_invocation(invocation, dispatch.is_some());
                commands.entity(entity).insert(created);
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
                if mode.interactive && accepted && !session.silent && !session.header_shown {
                    let card = mode.header_card(
                        &session.command,
                        session.branch.as_deref(),
                        session.profile.as_deref(),
                    );
                    hud.writer.write_block(&card);
                    session.header_shown = true;
                }
            }
        }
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
    preflight_steps: Query<&ChildOf, With<crate::steps::StoragePreflightStep>>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
) {
    for report in reports.read() {
        let free_label = format!("{:.1} GiB free", report.free_bytes as f64 / GIB as f64);
        let has_preflight = preflight_steps
            .iter()
            .any(|parent| parent.parent() == report.root);
        let mut defer_check = false;
        let mut duplicate = false;
        let mut silent = false;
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
                let line = mode.notice_line(NoticeStyle::Warning, warning);
                hud.writer.write_block(&line);
            }
            if matches!(
                report.phase,
                StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied
            ) && let Some(cache) = report.cache_bytes
            {
                let theme = mode.theme();
                let gauge = mode.storage_gauge(report.free_bytes, cache, 16);
                let text = format!(
                    "  {gauge}  {} free · {} compile caches\n",
                    theme.green(&format!("{:.1} GiB", report.free_bytes as f64 / GIB as f64)),
                    theme.gold(&format!("{:.1} GiB", cache as f64 / GIB as f64)),
                );
                hud.writer.write_block(&text);
            }
            continue;
        }
        match report.phase {
            StoragePhase::Check => {
                if !defer_check && !duplicate {
                    hud.writer
                        .write_stdout(&format!("Build storage: {free_label}\n"));
                }
            }
            StoragePhase::Preflight => {
                if !duplicate {
                    hud.writer
                        .write_stdout(&format!("Build storage: {free_label}\n"));
                }
            }
            StoragePhase::Finish => {
                let profile = report.profile.as_deref().unwrap_or("dev");
                hud.writer.write_stdout(&format!(
                    "Build storage: {free_label} after {profile} build\n"
                ));
            }
            StoragePhase::Report | StoragePhase::CleanPreview | StoragePhase::CleanApplied => {
                let cache = report.cache_bytes.unwrap_or(0) as f64 / GIB as f64;
                hud.writer.write_stdout(&format!(
                    "Build storage: {free_label}, {cache:.1} GiB of compile caches\n"
                ));
            }
        }
        if let Some(warning) = &report.warning {
            hud.writer.write_stderr(&format!("{warning}\n"));
        }
    }
}

fn present_notices(
    mut notices: MessageReader<Notice>,
    sessions: Query<&HudSession>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
) {
    for notice in notices.read() {
        let silent = notice
            .root
            .and_then(|root| sessions.get(root).ok())
            .is_some_and(|session| session.silent);
        if mode.interactive && !silent {
            let style = match notice.tone {
                NoticeTone::Info => NoticeStyle::Info,
                NoticeTone::Warning => NoticeStyle::Warning,
                NoticeTone::Stdout => NoticeStyle::Detail,
            };
            let line = mode.notice_line(style, &notice.text);
            hud.writer.write_block(&line);
            continue;
        }
        match notice.tone {
            NoticeTone::Stdout => {
                hud.writer.write_stdout(&format!("{}\n", notice.text));
            }
            NoticeTone::Info | NoticeTone::Warning => {
                hud.writer.write_stderr(&format!("{}\n", notice.text));
            }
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
            if passthrough {
                hud.writer.stop_ticker();
                hud.writer.clear_transient();
                let (done, total) = counter.counts(parent.parent());
                let banner = mode.step_banner(done, total, name.as_str());
                hud.writer.write_block(&banner);
                hud.active_step = Some(entity);
                hud.active_passthrough = true;
            } else {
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
            let detail = session.last_step_detail.take();
            let line = if *state == OperationState::Failed {
                mode.step_fail_line(name.as_str(), elapsed)
            } else {
                mode.step_done_line(name.as_str(), detail.as_deref(), elapsed)
            };
            hud.writer.write_block(&line);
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
    bootstraps: Query<&crate::tooling::Compiling>,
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
    if let Some(compiling) = bootstraps.iter().next() {
        hud.writer.start_ticker(wake.0.clone());
        let line = mode.active_line(
            hud.frame,
            0,
            0,
            "Updating development CLI",
            compiling.0.elapsed(),
            None,
        );
        hud.writer.draw_transient(&line);
        return;
    }
    let Some((_, name, parent, timing)) = steps.iter().next() else {
        hud.writer.stop_ticker();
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
    let line = mode.active_line(
        hud.frame,
        done,
        total,
        name.as_str(),
        timing.started.elapsed(),
        session.last_step_detail.as_deref(),
    );
    hud.writer.draw_transient(&line);
}

fn present_results(
    mut results: ResultOperations,
    artifacts: Query<&Artifact, With<vmux_ecs::Ready>>,
    mode: Res<TerminalMode>,
    mut hud: ResMut<Hud>,
    mut commands: Commands,
) {
    for (entity, mut result, session, diagnostic, children) in &mut results {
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
