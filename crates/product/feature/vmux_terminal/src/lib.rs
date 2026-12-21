#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(feature = "host")]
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
#[cfg(feature = "host")]
pub(crate) use host::{contract, launch, pid, plugin, process_monitor, snapshot, theme};
#[cfg(feature = "host")]
pub use settings::{TerminalSettings, TerminalSettingsPlugin, TerminalTheme};
#[cfg(feature = "host")]
pub use themes::{TerminalColorScheme, TerminalColorSchemes, TerminalPaletteLookup};

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
#[cfg(any(
    all(feature = "ui", any(target_os = "ios", target_os = "macos")),
    all(test, feature = "ui")
))]
mod render_model;

pub mod ui;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
pub mod settings;
#[cfg(feature = "host")]
pub mod themes;
