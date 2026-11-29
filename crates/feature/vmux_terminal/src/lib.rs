#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(host)]
pub use host::{
    AgentNewTerminalTab, AgentRun, AgentRunShell, AgentRunTerminal, AgentRunWithPlacementOverride,
    AgentShellMode, AgentTerminalSend, AwaitingProcessCreated, CommandLifecycleEvent,
    OscTitleChanged, PendingServiceCreate, PlacementMode, ProcessExited, ProcessExitedEvent,
    PtyExited, ReattachedTerminalBundle, RestartPty, RetainOnProcessExit, RunShellRequest,
    ShellMode, Terminal, TerminalBundle, TerminalContractPlugin, TerminalFontSizeChange,
    TerminalFontSizeCommand, TerminalGridSize, TerminalPlugin, TerminalReinputRequest,
    TerminalRequestPlugin, TerminalRestartRequest, TerminalSendRequest, TerminalStackSpawnRequest,
    TerminalStackSpawnSet, TerminalThemePlugin, TerminalToolPlugin, TerminalUiStateUpdates,
};
#[cfg(host)]
pub(crate) use host::{contract, launch, pid, plugin, process_monitor, snapshot, theme};

pub(crate) struct Feature;

impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

pub mod event;
#[cfg(any(ui, test))]
mod render_model;

pub mod ui;

#[cfg(host)]
mod driver;
#[cfg(host)]
mod host;
