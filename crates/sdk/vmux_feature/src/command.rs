pub use bar::{
    ClaimedUrl, CommandBarContextSnapshot, CommandBarDismiss, CommandBarOpenRequest,
    CommandBarPagesSnapshot, CommandBarProjectRoots, CommandBarState, CommandBarWorkDirectory,
    CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot, ContributedAgentModels,
    ContributedAgentModes, ContributedCommand, ContributedPage, ContributedPromptUrl,
    RegisteredPage, SortedContributedPages,
};
pub use binding_plugin::CommandBindingPlugin;
pub use definition::{
    CommandDefinition, CommandDispatch, CommandInvocation, CommandInvocationError, CommandMcp,
    CommandShortcut, CommandToolbar,
};
pub use descriptor::LocalizedCommandName;
pub use locale::ResolvedLocale;
pub use menu::{
    CommandContext, CommandMenuPlugin, MenuCommandSelected, MenuContribution, MenuResolveInput,
    MenuResolver, MenuSection, MenuSurface, MenuTarget, ResolvedMenu, ResolvedMenuItem,
    ResolvedMenuItemKind,
};
pub use message_plugin::CommandMessagePlugin;
pub use projector::{CommandBarOpenProjection, CommandBarProjector};
pub use runtime::{
    BindCommands, CommandBindingRegistration, CommandMessage, CommandMessageBinding,
    CommandMessageRegistration, CommandRuntimePlugin, DispatchCommandInvocations,
    ReadCommandRequests, WriteCommandBarSnapshots, WriteCommandRequests,
};
pub use shortcut::{
    Binding, ChordLookup, ChordMatch, KeyCombo, KeyContext, Keymap, KeymapConflict, KeymapTable,
    KeymapView, Modifiers, ResolvedKey, Shortcut, Source, When,
};
#[cfg(not(target_os = "ios"))]
pub use tab_gather::TabGather;
pub use vmux_macro::command;

#[doc(hidden)]
pub mod __private {
    pub use crate::command::CommandMessageRegistration;
    pub use serde_json;
}

mod bar;
mod binding_plugin;
mod definition;
mod descriptor;
mod locale;
mod menu;
mod message_plugin;
mod projector;
mod runtime;
mod shortcut;
#[cfg(not(target_os = "ios"))]
mod tab_gather;
