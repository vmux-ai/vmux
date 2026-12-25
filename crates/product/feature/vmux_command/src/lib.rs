#[cfg(feature = "host")]
pub use host::{
    AgentInvokeCommand, CommandBar, CommandBarNativeSize, CommandBarPanelActive, CommandBarPlugin,
    CommandPlugin, CommandToolPlugin, PendingCommandBarReveal, WriteCommandBarRequests,
};
pub use vmux_api::command_bar::CommandPaletteSurface;
pub use vmux_feature::command::{
    __private, BindCommands, Binding, ChordLookup, ChordMatch, ClaimedUrl,
    CommandBarContextSnapshot, CommandBarDismiss, CommandBarOpenProjection, CommandBarOpenRequest,
    CommandBarPagesSnapshot, CommandBarProjectRoots, CommandBarProjector, CommandBarState,
    CommandBarWorkDirectory, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
    CommandBindingPlugin, CommandBindingRegistration, CommandDefinition, CommandDispatch,
    CommandInvocation, CommandInvocationError, CommandMcp, CommandMessage, CommandMessageBinding,
    CommandMessagePlugin, CommandMessageRegistration, CommandRuntimePlugin, CommandShortcut,
    ContributedAgentModels, ContributedAgentModes, ContributedCommand, ContributedPage,
    ContributedPromptUrl, DispatchCommandInvocations, KeyCombo, KeyContext, Keymap, KeymapTable,
    KeymapView, LocalizedCommandName, Modifiers, ReadCommandRequests, RegisteredPage, ResolvedKey,
    ResolvedLocale, Shortcut, SortedContributedPages, Source, When, WriteCommandBarSnapshots,
    WriteCommandRequests, command,
};
#[cfg(feature = "ui")]
pub use vmux_ui::command_bar::{
    CommandBarPanel, CommandBarUi, CommandPalette, PaletteProps, ResultRow,
};

extern crate self as vmux_command;

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub struct Feature;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod storage;
