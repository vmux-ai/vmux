#[cfg(feature = "host")]
pub use grid::{
    CellFlags, CommandBlock, CommandBlockCompleted, CommandBlockPhase,
    DEFAULT_INLINE_IMAGE_BUDGET_BYTES, HyperlinkSpan, InlineImage, InlineImageAnchor,
    InlineImageBudget, InlineImageFormat, KITTY_FLAG_DISAMBIGUATE, KITTY_FLAG_REPORT_ALL_KEYS,
    KITTY_FLAG_REPORT_ALTERNATE, KITTY_FLAG_REPORT_EVENTS, KITTY_FLAG_REPORT_TEXT,
    KITTY_KEYBOARD_MAX_STACK_DEPTH, KittyKey, KittyKeyEncoded, KittyKeyEventType, KittyKeyInput,
    KittyKeyModifiers, ScreenBuffer, TerminalBytesReceived, TerminalCell, TerminalColor,
    TerminalCursor, TerminalGrid, TerminalGridPlugin, TerminalGridSet, TerminalModes,
    TerminalParser, TerminalResizeRequest, TerminalRow, TerminalSize, TerminalWriteReply,
};
#[cfg(feature = "host")]
pub use host::{
    AgentNewTerminalTab, AgentRun, AgentRunShell, AgentRunTerminal, AgentRunWithPlacementOverride,
    AgentShellMode, AgentTerminalSend, AwaitingProcessCreated, BufferPickerOpenRequested,
    ChooseBufferRequest, CommandLifecycleEvent, DeleteBufferRequest, DeletePasteBufferRequest,
    DetachOnRemove, ListBuffersRequest, LiveTerminal, MAX_PASTE_BUFFERS, OscTitleChanged,
    PasteBuffer, PasteBufferContent, PasteBufferEntityRequest, PasteBufferPreview,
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
pub use themes::{TerminalColorScheme, TerminalColorSchemes};
#[cfg(feature = "host")]
pub use vmux_process::grid;

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
#[cfg(feature = "ui")]
mod render_model;

pub mod ui;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
pub mod settings;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
pub mod themes;
