#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(host)]
pub use host::{
    AgentNewTerminalTab, AgentRun, AgentRunShell, AgentRunTerminal, AgentRunWithPlacementOverride,
    AgentShellMode, AgentTerminalSend, AwaitingProcessCreated, BufferPickerOpenRequested,
    ChooseBufferRequest, CommandLifecycleEvent, DeleteBufferRequest,
    DeletePasteBufferEntityRequest, DetachOnRemove, ListBuffersRequest, MAX_PASTE_BUFFERS,
    OscTitleChanged, PasteBuffer, PasteBufferContent, PasteBufferEntityRequest, PasteBufferPreview,
    PasteBufferRequest, PasteBufferStack, PendingServiceCreate, PipePaneRequest, PipePaneState,
    PlacementMode, ProcessExited, ProcessExitedEvent, PtyExited, PushPasteBuffer,
    ReattachedTerminalBundle, RestartPty, RetainOnProcessExit, RunShellRequest,
    SavedTerminalProcess, ShellMode, Terminal, TerminalBundle, TerminalContractPlugin,
    TerminalFontSizeChange, TerminalFontSizeCommand, TerminalGridSize, TerminalPlugin,
    TerminalReinputRequest, TerminalRequestPlugin, TerminalRestartRequest, TerminalSendRequest,
    TerminalStackSpawnRequest, TerminalStackSpawnSet, TerminalThemePlugin, TerminalToolPlugin,
    TerminalUiStateUpdates,
};
#[cfg(host)]
pub(crate) use host::{contract, launch, pid, plugin, process_monitor, snapshot, theme};
#[cfg(host)]
pub use settings::{TerminalSettings, TerminalSettingsPlugin, TerminalTheme};
#[cfg(host)]
pub use themes::{TerminalColorScheme, TerminalColorSchemes, TerminalPaletteLookup};

#[cfg(host)]
#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
#[cfg(any(ui, test))]
mod render_model;

pub mod ui;

#[cfg(host)]
mod driver;
#[cfg(host)]
mod host;
#[cfg(host)]
pub mod settings;
#[cfg(host)]
pub mod themes;
