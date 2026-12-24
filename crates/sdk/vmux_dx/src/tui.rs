use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_job::{BlockingTaskFailed, BlockingTaskPlugin, JobSet};
use vmux_tui_dom::{ThemePreset, ThemeStore};

use crate::repository::Checkout;
use crate::tui_render::{CockpitPlugin, CockpitSet, TerminalMode};
use crate::{Accepted, Completed, ExecutionSet, Running, Settings, Step};
use cockpit::CockpitSessionPlugin;
use control::TerminalIo;
use events::HudEventsPlugin;
use inspect::{InspectOutcome, InspectParent};
use live::HudLivePlugin;
use progress::HudProgressPlugin;
use prompt::PromptPlugin;
use results::HudResultsPlugin;
use terminal::{LiveWriter, RawTerminalSession, TerminalProbe};

mod cockpit;
mod control;
mod events;
mod inspect;
mod live;
mod progress;
pub(crate) mod progress_feed;
mod prompt;
mod results;
pub(crate) mod terminal;
#[cfg(test)]
mod tests;

#[derive(Resource, Default)]
pub(crate) struct TerminalSession(pub(crate) RawTerminalSession);

pub(crate) struct TuiPlugin;

impl bevy_app::Plugin for TuiPlugin {
    fn build(&self, app: &mut App) {
        let probe = TerminalProbe::current();
        app.insert_resource(TerminalMode {
            interactive: probe.interactive,
            color: probe.color,
            width: probe.width,
            theme: probe.theme,
        })
        .insert_resource(LiveWriter::new())
        .insert_resource(Hud::new())
        .insert_resource(TerminalSession::default())
        .add_message::<StorageReported>()
        .add_message::<Notice>()
        .add_message::<CleanPreviewed>()
        .add_message::<ArtifactObserved>()
        .add_plugins((
            CockpitPlugin,
            CockpitSessionPlugin,
            PromptPlugin,
            HudEventsPlugin,
            HudProgressPlugin,
            HudLivePlugin,
            HudResultsPlugin,
            BlockingTaskPlugin::<InspectOutcome>::default(),
        ))
        .configure_sets(
            Update,
            (
                TuiSet::Cockpit
                    .in_set(JobSet::Apply)
                    .after(crate::Stage::Initialize)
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
        );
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

#[derive(Resource)]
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

impl Hud {
    pub(super) fn new() -> Self {
        let embedded_page = std::env::var_os("VMUX_PROCESS_ID").is_some_and(|v| !v.is_empty());
        let expanded = std::env::var_os("VMUX_DX_TUI_EXPANDED").is_some_and(|v| v == "1");
        Self {
            frame: 0,
            last_tick: Instant::now(),
            active_step: None,
            active_passthrough: false,
            active_lock: None,
            bootstrap_compile: None,
            expanded,
            embedded_page,
            sidebar_open: !embedded_page,
            zoomed: false,
            focus_logs: true,
            step_scroll: 0,
            log_scroll: 0,
            follow_logs: true,
            live_session_active: false,
            saved_theme: ThemeStore::load(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoragePhase {
    Check,
    Preflight,
    Finish,
    Report,
    CleanPreview,
    CleanApplied,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct StorageReported {
    pub root: Entity,
    pub free_bytes: u64,
    pub cache_bytes: Option<u64>,
    pub warning: Option<String>,
    pub phase: StoragePhase,
    pub profile: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeTone {
    Info,
    Warning,
    Stdout,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct Notice {
    pub root: Option<Entity>,
    pub tone: NoticeTone,
    pub text: String,
}

impl Notice {
    pub(crate) fn stdout(root: Option<Entity>, text: impl Into<String>) -> Self {
        Self {
            root,
            tone: NoticeTone::Stdout,
            text: text.into(),
        }
    }
}

#[derive(Message, Clone, Debug)]
pub(crate) struct CleanPreviewed {
    pub root: Entity,
    pub reclaimable_count: usize,
    pub free_bytes: u64,
    pub cache_bytes: u64,
    pub targets: Vec<PathBuf>,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct ArtifactObserved {
    pub root: Entity,
    pub path: PathBuf,
    pub commit: Option<String>,
}

impl ArtifactObserved {
    pub(crate) fn new(root: Entity, path: PathBuf, commit: Option<String>) -> Self {
        Self { root, path, commit }
    }
}

#[derive(Component)]
pub(crate) struct PassthroughStep;

#[derive(Component)]
pub(crate) struct CleanConfirming;

#[derive(Component)]
pub(crate) struct HeaderShown;

#[derive(Component)]
pub(crate) struct FailedDiagnostic(pub String);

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

impl HudSession {
    pub(super) fn from_invocation(invocation: &CliInvocation, has_dispatch: bool) -> Self {
        let meta = HudCommandMeta::from((invocation, has_dispatch));
        let branch = vmux_ecs::cli::CliArgValue::from((invocation, "branch"))
            .0
            .or_else(|| vmux_ecs::cli::CliArgValue::from((invocation, "name")).0)
            .map(str::to_owned);
        let profile = vmux_ecs::cli::CliArgValue::from((invocation, "build-profile"))
            .0
            .map(str::to_owned);
        let header_shown = std::env::var_os("VMUX_DX_HUD_HEADER").is_some_and(|v| v == "1");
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

pub(super) struct HudCommandMeta {
    pub(super) display: String,
    pub(super) silent: bool,
    pub(super) started: Instant,
}

impl From<(&CliInvocation, bool)> for HudCommandMeta {
    fn from((invocation, has_dispatch): (&CliInvocation, bool)) -> Self {
        let silent = has_dispatch
            || matches!(
                invocation.command.as_str(),
                "dx.internal"
                    | "dx.ci-scope"
                    | "dx.ci-native"
                    | "dx.example"
                    | "dx.new"
                    | "dx.init"
                    | "dx.bundle"
                    | "dx.release"
                    | "dx.checks.release"
                    | "dx.help"
                    | "dx.update"
                    | "dx.tui"
                    | "dx.workflow.list"
                    | "dx.check"
            )
            || invocation.command.starts_with("dx.ci.")
            || invocation.command.starts_with("dx.check.")
            || invocation.command.starts_with("dx.demo.")
            || invocation.command.starts_with("dx.wt.")
            || invocation.command.starts_with("dx.worktree.")
            || invocation.command.starts_with("dx.new.");
        let display = match invocation.command.as_str() {
            "dx.desktop" => "desktop".into(),
            "dx.run" => "run".into(),
            "dx.build" => "build".into(),
            "dx.new" => "new".into(),
            "dx.init" => "init".into(),
            "dx.serve" => "serve".into(),
            "dx.bundle" => "bundle".into(),
            "dx.release" => "release".into(),
            "dx.checks.release" => "dx release".into(),
            "dx.stop" => "stop".into(),
            "dx.test" => "test".into(),
            "dx.lint" => "lint".into(),
            "dx.doctor" => "doctor".into(),
            "dx.setup" => "setup".into(),
            "dx.reset-layout" => "reset-layout".into(),
            "dx.cache.status" => "cache status".into(),
            "dx.cache.clean" => "cache clean".into(),
            "dx.workflow.run" => "workflow".into(),
            other => other.trim_start_matches("dx.").replace('.', " "),
        };
        Self {
            display,
            silent,
            started: Instant::now(),
        }
    }
}

#[derive(Component)]
pub(super) struct StepTiming {
    pub(super) started: Instant,
    pub(super) finished: Option<Duration>,
    announced: bool,
    reported_done: bool,
}

#[derive(Component)]
pub(super) struct LockWaitTiming {
    pub(super) started: Instant,
    pub(super) announced: bool,
}

#[derive(Component)]
pub(super) struct InspectJob(pub(super) Entity);

#[derive(Component)]
pub(super) struct CockpitActive(pub(super) Entity);

#[derive(Component)]
pub(super) struct PromptActive(pub(super) Entity);

#[derive(Component)]
pub(super) struct ResultPresented;

pub(super) type IncomingCockpits<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static CliInvocation),
    (
        Without<InspectJob>,
        Without<CockpitActive>,
        Without<CliResult>,
    ),
>;

type FinishedInspections<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static InspectOutcome>,
        Option<&'static BlockingTaskFailed<InspectOutcome>>,
        &'static InspectParent,
        &'static ChildOf,
    ),
    Or<(
        With<InspectOutcome>,
        With<BlockingTaskFailed<InspectOutcome>>,
    )>,
>;

pub(super) type SessionCandidates<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        Option<&'static crate::workspace::Dispatch>,
        Option<&'static Checkout>,
        Option<&'static Settings>,
        Has<Accepted>,
        Option<&'static mut HudSession>,
    ),
    Without<CliResult>,
>;

pub(super) type RunningSteps<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static ChildOf,
        Has<PassthroughStep>,
        Has<Running>,
        Has<Completed>,
        &'static OperationState,
        Option<&'static mut StepTiming>,
    ),
    With<Step>,
>;

pub(super) type ResultOperations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut CliResult,
        Option<&'static HudSession>,
        Option<&'static FailedDiagnostic>,
        Option<&'static Children>,
    ),
    (Added<CliResult>, Without<ResultPresented>),
>;
