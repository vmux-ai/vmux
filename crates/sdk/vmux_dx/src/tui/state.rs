use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;
use vmux_ecs::time::Clock;

use super::terminal::RawTerminalSession;
use crate::environment::{EnvVar, Environment};

#[derive(Component, Default)]
pub(crate) struct TerminalSession(pub(crate) RawTerminalSession);

#[derive(Resource, Clone, Copy, Debug, Default)]
pub(crate) struct TuiEnvConfig {
    pub(crate) embedded_page: bool,
    pub(crate) expanded: bool,
    pub(crate) header_shown: bool,
    pub(crate) verbose: bool,
}

impl From<&Environment> for TuiEnvConfig {
    fn from(process_env: &Environment) -> Self {
        Self {
            embedded_page: EnvVar::from((&process_env, "VMUX_PROCESS_ID"))
                .0
                .is_some_and(|v| !v.is_empty()),
            expanded: EnvVar::from((&process_env, "VMUX_DX_TUI_EXPANDED"))
                .0
                .is_some_and(|v| v == "1"),
            header_shown: EnvVar::from((&process_env, "VMUX_DX_HUD_HEADER"))
                .0
                .is_some_and(|v| v == "1"),
            verbose: EnvVar::from((&process_env, "VMUX_VERBOSE"))
                .0
                .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")),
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
pub(crate) struct CleanPreviewed {
    pub root: Entity,
    pub reclaimable_count: usize,
    pub free_bytes: u64,
    pub cache_bytes: u64,
    pub targets: Vec<PathBuf>,
}

#[derive(Component)]
pub(crate) struct PassthroughStep;

#[derive(Component)]
pub(crate) struct CleanConfirming;

#[derive(Component)]
pub(crate) struct HeaderShown;

#[derive(Component)]
pub(crate) struct FailedDiagnostic(pub String);

pub(super) struct HudCommandMeta<'a> {
    pub(super) invocation: &'a CliInvocation,
    pub(super) display: String,
    pub(super) silent: bool,
    pub(super) started: Instant,
}

impl<'a> From<(&'a CliInvocation, bool)> for HudCommandMeta<'a> {
    fn from((invocation, has_dispatch): (&'a CliInvocation, bool)) -> Self {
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
                    | "dx.doctor"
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
            invocation,
            display,
            silent,
            started: Instant::from(&Clock::default()),
        }
    }
}

#[derive(Component)]
pub(super) struct StepTiming {
    pub(super) started: Instant,
    pub(super) finished: Option<Duration>,
    pub(super) announced: bool,
    pub(super) reported_done: bool,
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
