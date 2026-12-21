#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(all(feature = "host", not(target_os = "ios")))]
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
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub(crate) use host::{contract, launch, pid, plugin, process_monitor, snapshot, theme};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use settings::{TerminalSettings, TerminalSettingsPlugin, TerminalTheme};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use themes::{TerminalColorScheme, TerminalColorSchemes, TerminalPaletteLookup};

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
#[cfg(any(
    all(feature = "ui", any(target_os = "ios", target_os = "macos")),
    all(test, feature = "ui")
))]
mod render_model;

pub mod ui;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod driver;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod platform;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod settings;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod themes;
