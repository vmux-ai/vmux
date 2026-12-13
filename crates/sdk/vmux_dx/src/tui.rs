use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_job::{JobOwner, JobPlugin, JobResult, JobSet};
use vmux_tui_dom::{ThemePreset, ThemeStore};

use crate::driver::debug::Task;
use crate::driver::tui::{InspectCockpit, LiveWriter, Terminal, TerminalSession};
use crate::repository::Checkout;
use crate::tui_render::{CockpitPlugin, CockpitSet, TerminalMode};
use crate::{Accepted, Completed, ExecutionSet, Running, Settings, Step};
use cockpit::CockpitSessionPlugin;
use events::HudEventsPlugin;
use live::HudLivePlugin;
use progress::HudProgressPlugin;

mod cockpit;
mod events;
mod live;
mod progress;
#[cfg(test)]
mod tests;

pub(crate) struct TuiPlugin;

impl bevy_app::Plugin for TuiPlugin {
    fn build(&self, app: &mut App) {
        let (interactive, color, width, theme) = Terminal::probe();
        app.insert_resource(TerminalMode {
            interactive,
            color,
            width,
            theme,
        })
        .insert_resource(Hud::new())
        .insert_resource(TerminalSession::default())
        .add_message::<StorageReported>()
        .add_message::<Notice>()
        .add_message::<CleanPreviewed>()
        .add_message::<ArtifactObserved>()
        .add_plugins((
            CockpitPlugin,
            CockpitSessionPlugin,
            HudEventsPlugin,
            HudProgressPlugin,
            HudLivePlugin,
            JobPlugin::<Task<InspectCockpit>>::default(),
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
                TuiSet::Present
                    .after(TuiSet::Flush)
                    .after(ExecutionSet::Finish)
                    .after(crate::tooling::Stage::Finish),
                (
                    PresentSet::Session,
                    PresentSet::Events,
                    PresentSet::Steps,
                    PresentSet::Live,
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
pub(super) enum PresentSet {
    Session,
    Events,
    Steps,
    Live,
}

#[derive(Resource)]
pub(crate) struct Hud {
    pub(super) writer: LiveWriter,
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
        let embedded_page = Terminal::in_vmux_layout();
        let expanded = std::env::var_os("VMUX_DX_TUI_EXPANDED").is_some_and(|v| v == "1");
        Self {
            writer: LiveWriter::new(),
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
        let silent = HudCommandMeta(invocation).is_silent(has_dispatch);
        let command = HudCommandMeta(invocation).display_command();
        let branch = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("branch")
            .or_else(|| vmux_ecs::cli::CliInvocationOps(invocation).value("name"))
            .map(str::to_owned);
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .map(str::to_owned);
        let header_shown = std::env::var_os("VMUX_DX_HUD_HEADER").is_some_and(|v| v == "1");
        Self {
            command,
            branch,
            commit: None,
            profile,
            artifact: None,
            free_bytes: None,
            pending_check_storage: None,
            preflight_storage_reported: false,
            clean_applied: false,
            last_step_detail: None,
            started: Instant::now(),
            header_shown,
            silent,
        }
    }
}

pub(super) struct HudSessionMut<'a>(pub(super) &'a mut HudSession);

impl HudSessionMut<'_> {
    pub(super) fn retarget(&mut self, invocation: &CliInvocation) {
        self.0.command = HudCommandMeta(invocation).display_command();
        self.0.branch = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("branch")
            .map(str::to_owned);
        self.0.profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .map(str::to_owned);
        self.0.silent = HudCommandMeta(invocation).is_silent(false);
        self.0.started = Instant::now();
    }
}

struct HudCommandMeta<'a>(&'a CliInvocation);

impl HudCommandMeta<'_> {
    fn is_silent(&self, has_dispatch: bool) -> bool {
        has_dispatch
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.internal")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.ci-scope")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.ci-native")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.example")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.new")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.init")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.bundle")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.release")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.checks.release")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.help")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.update")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.tui")
            || vmux_ecs::cli::CliInvocationOps(self.0).is("dx.workflow.list")
            || self.0.command.starts_with("dx.ci.")
    }

    fn display_command(&self) -> String {
        match self.0.command.as_str() {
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

pub(super) type FinishedInspections<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static JobResult<Task<InspectCockpit>>,
        &'static JobOwner<Task<InspectCockpit>>,
        &'static ChildOf,
    ),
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
