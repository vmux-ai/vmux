pub use crate::host_contract::{
    CommandBar, CommandBarEmitReady, CommandBarFocusRequested, CommandBarNativeOverlay,
    CommandBarNativeSize, CommandBarPanelActive, CommandBarPanelFocused, CommandBarQueryChanged,
    CommandBarSet, CommandBarVisitedUrl, CommandBarWindowed, ContributedCommandChosen,
    ContributionActivated, HostsLauncher, LauncherDismissRequest, OverlayShownInline,
    PendingCommandBarReveal, RendersLauncherPanel, RestoreKeyboardToStack,
};
pub use bar::{
    ClaimedUrl, CommandBarContextSnapshot, CommandBarDismiss, CommandBarOpenRequest,
    CommandBarPagesSnapshot, CommandBarProjectRoots, CommandBarState, CommandBarWorkDirectory,
    CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot, ContributedAgentModels,
    ContributedAgentModes, ContributedCommand, ContributedPage, ContributedPromptUrl,
    RegisteredPage, SortedContributedPages,
};
pub use binding_plugin::CommandBindingPlugin;
pub use definition::{
    CommandCaller, CommandDefinition, CommandDispatch, CommandInvocation, CommandInvocationError,
    CommandMcp, CommandShortcut, CommandToolbar,
};
pub use descriptor::LocalizedCommandName;
pub use locale::ResolvedLocale;
pub use mapped_plugin::MappedCommandPlugin;
pub use menu::{
    CommandContext, CommandMenuPlugin, MenuCommandSelected, MenuContribution, MenuResolveInput,
    MenuSection, MenuSurface, MenuTarget, ResolvedMenu, ResolvedMenuItem, ResolvedMenuItemKind,
};
pub use message_plugin::CommandMessagePlugin;
pub use projector::{
    CommandBarContribution, CommandBarContributionFilter, CommandBarOpenProjection,
    ProjectedCommandBarOpen,
};
pub use runtime::{
    BindCommands, CommandBindingRegistration, CommandMessage, CommandMessageBinding,
    CommandMessageRegistration, CommandRuntimePlugin, DispatchCommandInvocations,
    ReadCommandRequests, WriteCommandBarSnapshots, WriteCommandRequests,
};
pub use shortcut::{
    BareEscape, Binding, ChordLookup, ChordMatch, ClaimedCombo, DirectCommand, HasChordPrefix,
    KeyCombo, KeyContext, KeyLabel, Keymap, KeymapConflict, KeymapTable, KeymapView, Modifiers,
    NormalizedWhen, ResolvedKey, ScopedCommand, Shortcut, ShortcutResolves, Source, When,
};
pub use vmux_macro::command;

#[doc(hidden)]
pub mod __private {
    pub use crate::command::CommandMessageRegistration;
    pub use bevy_ecs::prelude::Entity;
    pub use serde_json;
}

mod bar;
mod binding_plugin;
mod definition;
mod descriptor;
mod locale;
mod mapped_plugin;
mod menu;
mod message_plugin;
mod projector;
mod runtime;
mod shortcut;
