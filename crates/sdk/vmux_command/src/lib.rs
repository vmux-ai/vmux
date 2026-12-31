#[cfg(feature = "host")]
pub use host::{CommandPlugin, WriteCommandBarRequests};
pub use vmux_api::command_bar::CommandPaletteSurface;
pub use vmux_manifest::command::{
    __private, BindCommands, Binding, ChordLookup, ChordMatch, ClaimedUrl, CommandBar,
    CommandBarContextSnapshot, CommandBarContribution, CommandBarContributionFilter,
    CommandBarDismiss, CommandBarEmitReady, CommandBarFocusRequested, CommandBarNativeOverlay,
    CommandBarNativeSize, CommandBarOpenProjection, CommandBarOpenRequest, CommandBarPagesSnapshot,
    CommandBarPanelActive, CommandBarPanelFocused, CommandBarProjectRoots, CommandBarQueryChanged,
    CommandBarSet, CommandBarState, CommandBarVisitedUrl, CommandBarWindowed,
    CommandBarWorkDirectory, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
    CommandBindingPlugin, CommandBindingRegistration, CommandContext, CommandDefinition,
    CommandDispatch, CommandInvocation, CommandInvocationError, CommandMcp, CommandMenuPlugin,
    CommandMessage, CommandMessageBinding, CommandMessagePlugin, CommandMessageRegistration,
    CommandRuntimePlugin, CommandShortcut, ContributedAgentModels, ContributedAgentModes,
    ContributedCommand, ContributedCommandChosen, ContributedPage, ContributedPromptUrl,
    ContributionActivated, DispatchCommandInvocations, HostsLauncher, KeyCombo, KeyContext, Keymap,
    KeymapTable, KeymapView, LauncherDismissRequest, LocalizedCommandName, MenuCommandSelected,
    MenuContribution, MenuResolveInput, MenuSection, MenuSurface, MenuTarget, Modifiers,
    NormalizedWhen, OverlayShownInline, PendingCommandBarReveal, ProjectedCommandBarOpen,
    ReadCommandRequests, RegisteredPage, RendersLauncherPanel, ResolvedKey, ResolvedLocale,
    ResolvedMenu, ResolvedMenuItem, ResolvedMenuItemKind, RestoreKeyboardToStack, Shortcut,
    SortedContributedPages, Source, When, WriteCommandBarSnapshots, WriteCommandRequests, command,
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
