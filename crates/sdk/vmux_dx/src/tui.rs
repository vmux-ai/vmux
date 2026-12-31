use std::mem;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgValue, CliInvocation, CliOutcome};
use vmux_ecs::time::Clock;
use vmux_ecs::{CreatedAt, OperationState, Ready};
use vmux_job::{JobSet, WorkerTaskPlugin};

use crate::environment::ProcessEnvironment;
use crate::platform::SignalPending;
use crate::steps::StorageCleanStep;
use crate::tui_render::{
    CardRenderer, CleanPrompt, CockpitPlugin, CockpitSet, ErrorHint, PromptDecided, PromptFrame,
    PromptSelection, RenderedFrame, TerminalMode,
};
use crate::tui_theme::{Theme, ThemePreset, ThemeSurface};
use crate::{Artifact, Attempt, ExecutionSet, Predecessor, Stage, Step, Tail};
use cockpit::CockpitSessionPlugin;
use control::TerminalIo;
use inspect::InspectOutcome;
use live::HudLivePlugin;
use progress::HudProgressPlugin;
use progress_feed::FEED;
use state::{HudCommandMeta, PromptActive, ResultPresented};
use terminal::{LiveWriter, TerminalProbe};

pub(crate) use state::{
    CleanConfirming, CleanPreviewed, FailedDiagnostic, HeaderShown, NoticeTone, PassthroughStep,
    StoragePhase, StorageReported, TerminalSession, TuiEnvConfig,
};
use state::{CockpitActive, InspectJob, LockWaitTiming, StepTiming};

mod cockpit;
mod control;
mod inspect;
mod live;
mod preferences;
mod progress;
pub(crate) mod progress_feed;
mod state;
pub(crate) mod terminal;
#[cfg(test)]
mod tests;

pub(crate) struct TuiPlugin;

impl bevy_app::Plugin for TuiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProcessEnvironment>();
        let process_env = app.world().resource::<ProcessEnvironment>().0.clone();
        let env_config = TuiEnvConfig::from(&process_env);
        FEED.verbose.store(env_config.verbose, Ordering::Release);
        let probe = TerminalProbe::from(&process_env);
        if app
            .world_mut()
            .query_filtered::<Entity, With<TerminalMode>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("DX terminal mode"),
                TerminalMode {
                    interactive: probe.interactive,
                    color: probe.color,
                    width: probe.width,
                    theme: probe.theme,
                },
            ));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<Hud>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("DX TUI session"),
                LiveWriter::default(),
                Hud::from((env_config, probe.theme)),
                TerminalSession::default(),
            ));
        }
        app.insert_resource(env_config)
            .add_message::<StorageReported>()
            .add_message::<Notice>()
            .add_message::<CleanPreviewed>()
            .add_message::<ArtifactObserved>()
            .add_plugins((
                CockpitPlugin,
                CockpitSessionPlugin,
                HudProgressPlugin,
                HudLivePlugin,
                WorkerTaskPlugin::<InspectOutcome>::default(),
            ))
            .configure_sets(
                Update,
                (
                    TuiSet::Cockpit
                        .in_set(JobSet::Apply)
                        .after(Stage::Initialize)
                        .before(crate::repository_selection::Stage::Resolve),
                    TuiSet::Prompt
                        .in_set(JobSet::Apply)
                        .after(crate::storage_runtime::Stage::Release),
                    TuiSet::Interactive
                        .after(TuiSet::Cockpit)
                        .after(TuiSet::Prompt)
                        .before(CockpitSet::Input),
                    CockpitSet::Input.after(TuiSet::Interactive),
                    CockpitSet::Render.after(CockpitSet::Input),
                    TuiSet::Flush.after(CockpitSet::Render),
                    (FlushSet::Cockpit, FlushSet::Prompt)
                        .chain()
                        .in_set(TuiSet::Flush),
                    TuiSet::Present
                        .after(TuiSet::Flush)
                        .after(ExecutionSet::Finish)
                        .after(crate::tooling::Stage::Finish),
                    (
                        PresentSet::Session,
                        PresentSet::Events,
                        PresentSet::Steps,
                        PresentSet::Live,
                        PresentSet::Results,
                    )
                        .chain()
                        .in_set(TuiSet::Present),
                ),
            )
            .add_systems(
                Update,
                (open_prompt, cancel_prompt).chain().in_set(TuiSet::Prompt),
            )
            .add_systems(Update, finish_prompt.in_set(FlushSet::Prompt))
            .add_systems(Update, present_results.in_set(PresentSet::Results));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TuiSet {
    Cockpit,
    Prompt,
    Interactive,
    Flush,
    Present,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum FlushSet {
    Cockpit,
    Prompt,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum PresentSet {
    Session,
    Events,
    Steps,
    Live,
    Results,
}

#[derive(Component)]
pub(crate) struct Hud {
    pub(super) frame: usize,
    pub(super) last_tick: Instant,
    pub(super) active_step: Option<Entity>,
    pub(super) active_passthrough: bool,
    pub(super) active_lock: Option<(Entity, PathBuf, Instant)>,
    pub(super) bootstrap_compile: Option<(Entity, Instant)>,
    pub(crate) expanded: bool,
    pub(super) embedded_page: bool,
    pub(super) sidebar_open: bool,
    pub(super) zoomed: bool,
    pub(super) focus_logs: bool,
    pub(super) step_scroll: usize,
    pub(super) log_scroll: usize,
    pub(super) follow_logs: bool,
    pub(crate) live_session_active: bool,
    saved_theme: ThemePreset,
}

impl From<(TuiEnvConfig, ThemePreset)> for Hud {
    fn from((env_config, saved_theme): (TuiEnvConfig, ThemePreset)) -> Self {
        Self {
            frame: 0,
            last_tick: Instant::now(),
            active_step: None,
            active_passthrough: false,
            active_lock: None,
            bootstrap_compile: None,
            expanded: env_config.expanded,
            embedded_page: env_config.embedded_page,
            sidebar_open: !env_config.embedded_page,
            zoomed: false,
            focus_logs: true,
            step_scroll: 0,
            log_scroll: 0,
            follow_logs: true,
            live_session_active: false,
            saved_theme,
        }
    }
}

#[derive(Message, Clone, Debug)]
pub(crate) struct Notice {
    pub root: Option<Entity>,
    pub tone: NoticeTone,
    pub text: String,
}

impl<S: Into<String>> From<(Option<Entity>, S)> for Notice {
    fn from((root, text): (Option<Entity>, S)) -> Self {
        Self {
            root,
            tone: NoticeTone::Stdout,
            text: text.into(),
        }
    }
}

#[derive(Message, Clone, Debug)]
pub(crate) struct ArtifactObserved {
    pub root: Entity,
    pub path: PathBuf,
    pub commit: Option<String>,
}

#[derive(Component)]
pub(crate) struct HudSession {
    pub(super) command: String,
    pub(super) branch: Option<String>,
    pub(super) commit: Option<String>,
    pub(super) profile: Option<String>,
    pub(super) artifact: Option<PathBuf>,
    pub(super) free_bytes: Option<u64>,
    pub(super) pending_check_storage: Option<String>,
    pub(super) preflight_storage_reported: bool,
    pub(super) clean_applied: bool,
    pub(super) last_step_detail: Option<String>,
    pub(super) started: Instant,
    pub(super) header_shown: bool,
    pub(super) silent: bool,
}

impl From<(&CliInvocation, bool, bool)> for HudSession {
    fn from((invocation, has_dispatch, header_shown): (&CliInvocation, bool, bool)) -> Self {
        let meta = HudCommandMeta::from((invocation, has_dispatch));
        let branch = CliArgValue::from((meta.invocation, "branch"))
            .0
            .or_else(|| CliArgValue::from((meta.invocation, "name")).0)
            .map(str::to_owned);
        let profile = CliArgValue::from((meta.invocation, "build-profile"))
            .0
            .map(str::to_owned);
        Self {
            command: meta.display,
            branch,
            commit: None,
            profile,
            artifact: None,
            free_bytes: None,
            pending_check_storage: None,
            preflight_storage_reported: false,
            clean_applied: false,
            last_step_detail: None,
            started: meta.started,
            header_shown,
            silent: meta.silent,
        }
    }
}

fn open_prompt(
    mut previews: MessageReader<CleanPreviewed>,
    mode: Single<&TerminalMode>,
    existing: Query<(), With<CleanConfirming>>,
    mut hud: Single<&mut Hud>,
    mut output: TerminalIo,
    mut commands: Commands,
) {
    for preview in previews.read() {
        if !mode.interactive || preview.reclaimable_count == 0 || existing.contains(preview.root) {
            continue;
        }
        hud.live_session_active = false;
        hud.expanded = false;
        output.stop_ticker();
        output.clear_transient();
        let prompt = commands
            .spawn((
                CleanPrompt {
                    reclaimable_count: preview.reclaimable_count,
                    free_bytes: preview.free_bytes,
                    cache_bytes: preview.cache_bytes,
                    targets: preview.targets.clone(),
                },
                PromptSelection(true),
                PromptFrame(0),
                RenderedFrame::default(),
                ChildOf(preview.root),
            ))
            .id();
        commands
            .entity(preview.root)
            .insert((CleanConfirming, PromptActive(prompt)));
    }
}

fn cancel_prompt(
    active: Query<(Entity, &PromptActive), With<CleanConfirming>>,
    mut session: TerminalIo,
    mut commands: Commands,
) {
    if SignalPending::from(()).0.is_none() {
        return;
    }
    for (root, handle) in &active {
        session.deactivate();
        commands.entity(handle.0).despawn();
        commands
            .entity(root)
            .remove::<(CleanConfirming, PromptActive)>();
    }
}

fn finish_prompt(
    mut decisions: MessageReader<PromptDecided>,
    mut roots: Query<(&mut Tail, &PromptActive), With<CleanConfirming>>,
    mut io: TerminalIo,
    mode: Single<&TerminalMode>,
    mut commands: Commands,
) {
    for decision in decisions.read() {
        let Ok((mut tail, handle)) = roots.get_mut(decision.root) else {
            continue;
        };
        io.deactivate();
        commands.entity(handle.0).despawn();
        commands
            .entity(decision.root)
            .remove::<(CleanConfirming, PromptActive)>();
        if decision.confirmed {
            let mut step = commands.spawn((
                Step,
                Name::new("Clean build cache"),
                StorageCleanStep {
                    apply: true,
                    allowed_targets: Some(decision.targets.clone()),
                },
                OperationState::Pending,
                CreatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(decision.root),
                Attempt(1),
            ));
            if let Some(previous) = tail.0 {
                step.insert(Predecessor(previous));
            }
            tail.0 = Some(step.id());
        } else if mode.interactive {
            let theme = Theme::from(**mode);
            let line = format!(
                "{}  {} {}\n",
                ThemeSurface::Muted(theme, "│"),
                ThemeSurface::Muted(theme, "·"),
                ThemeSurface::Muted(theme, "Kept preview only; no caches deleted.")
            );
            io.write_stderr(&line);
        }
    }
}

fn present_results(
    mut results: Query<
        (
            Entity,
            &mut CliOutcome,
            Option<&HudSession>,
            Option<&FailedDiagnostic>,
            Option<&Children>,
        ),
        (Added<CliOutcome>, Without<ResultPresented>),
    >,
    artifacts: Query<&Artifact, With<Ready>>,
    mode: Single<&TerminalMode>,
    mut hud: Single<&mut Hud>,
    mut output: TerminalIo,
    mut commands: Commands,
) {
    for (entity, mut result, hud_session, diagnostic, children) in &mut results {
        let failure_tail = FEED
            .failure_tail
            .lock()
            .map(|mut tail| mem::take(&mut *tail))
            .unwrap_or_default();
        FEED.quiet.store(false, Ordering::Release);
        let () = (&*FEED).into();
        if hud.live_session_active {
            output.deactivate();
            (hud.live_session_active, hud.expanded) = (false, false);
        }
        output.stop_ticker();
        output.clear_transient();
        commands.entity(entity).insert(ResultPresented);
        if !failure_tail.is_empty() {
            output.write_stderr(&format!("{}\n", failure_tail.join("\n")));
        }
        let ready_artifacts: Vec<PathBuf> = children
            .into_iter()
            .flat_map(|list| list.iter())
            .filter_map(|child| artifacts.get(child).ok().map(|a| a.0.clone()))
            .collect();
        if !mode.interactive || hud_session.is_some_and(|s| s.silent) {
            if let Some(line) = hud_session.and_then(|s| s.pending_check_storage.as_deref()) {
                output.write_stdout(line);
            }
            if matches!(&result.0, Ok(0)) {
                for path in &ready_artifacts {
                    let line = format!("Ready artifact: {}\n", path.display());
                    output.write_stdout(&line);
                }
            } else if let (Ok(_), Some(d)) = (&result.0, diagnostic) {
                output.write_stderr(&format!("vmux: {}\n", d.0));
            }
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
                    let card = String::from(CardRenderer::from((
                        **mode,
                        cmd,
                        (s.branch.as_deref(), s.commit.as_deref()),
                        s.profile.as_deref(),
                        artifact,
                        s.free_bytes,
                        Clock::real().elapsed_since(s.started),
                    )));
                    output.write_stderr(&card);
                }
            }
            Ok(_) => {
                if let Some(d) = diagnostic {
                    let hint = <&str>::try_from(ErrorHint(&d.0)).ok();
                    let card = String::from(CardRenderer::from((**mode, d.0.as_str(), hint)));
                    output.write_stderr(&card);
                }
            }
            Err(error) => {
                let hint = <&str>::try_from(ErrorHint(error)).ok();
                let card = String::from(CardRenderer::from((**mode, error.as_str(), hint)));
                output.write_stderr(&card);
                result.0 = Ok(1);
            }
        }
    }
}
