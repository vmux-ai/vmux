#[cfg(feature = "host")]
pub use host::{
    AgentInvokeCommand, CommandBar, CommandBarNativeSize, CommandBarPanelActive, CommandBarPlugin,
    CommandPlugin, CommandToolPlugin, PendingCommandBarReveal, WriteCommandBarRequests,
};
pub use vmux_api::command_bar::CommandPaletteSurface;
pub use vmux_manifest::command::{
    __private, BindCommands, Binding, ChordLookup, ChordMatch, ClaimedUrl,
    CommandBarContextSnapshot, CommandBarContribution, CommandBarContributionFilter,
    CommandBarDismiss, CommandBarOpenProjection, CommandBarOpenRequest, CommandBarPagesSnapshot,
    CommandBarProjectRoots, CommandBarState, CommandBarWorkDirectory, CommandBarWorkSnapshot,
    CommandBarWorkspaceSnapshot, CommandBindingPlugin, CommandBindingRegistration, CommandContext,
    CommandDefinition, CommandDispatch, CommandInvocation, CommandInvocationError, CommandMcp,
    CommandMenuPlugin, CommandMessage, CommandMessageBinding, CommandMessagePlugin,
    CommandMessageRegistration, CommandRuntimePlugin, CommandShortcut, ContributedAgentModels,
    ContributedAgentModes, ContributedCommand, ContributedPage, ContributedPromptUrl,
    DispatchCommandInvocations, KeyCombo, KeyContext, Keymap, KeymapTable, KeymapView,
    LocalizedCommandName, MenuCommandSelected, MenuContribution, MenuResolveInput, MenuSection,
    MenuSurface, MenuTarget, Modifiers, NormalizedWhen, ProjectedCommandBarOpen,
    ReadCommandRequests, RegisteredPage, ResolvedKey, ResolvedLocale, ResolvedMenu,
    ResolvedMenuItem, ResolvedMenuItemKind, Shortcut, SortedContributedPages, Source, When,
    WriteCommandBarSnapshots, WriteCommandRequests, command,
};
#[cfg(feature = "ui")]
pub use vmux_ui::command_bar::{
    CommandBarPanel, CommandBarUi, CommandPalette, PaletteProps, ResultRow,
};

extern crate self as vmux_command;

#[cfg(feature = "host")]
#[vmux_manifest::manifest]
pub struct Feature;

#[cfg(feature = "host")]
mod host;
