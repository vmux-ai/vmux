#![cfg_attr(ui, allow(non_snake_case))]

#[cfg(host)]
pub use core::{
    BindCommands, Binding, ChordLookup, ChordMatch, CommandArguments, CommandBinding,
    CommandBindingRegistration, CommandDefinition, CommandDefinitionOps, CommandDispatch,
    CommandGroupId, CommandInvocation, CommandMcp, CommandMessage, CommandRuntimePlugin,
    CommandShortcut, CommandShortcutsOps, DispatchCommandInvocations, KeyCombo, KeyContext, Keymap,
    KeymapMut, KeymapOps, Modifiers, ReadCommandRequests, ResolvedKey, ResolvedLocale, Shortcut,
    Source, When, WriteCommandBarSnapshots, WriteCommandRequests,
};
#[cfg(all(host, feature = "host"))]
pub use host::{
    AgentInvokeCommand, ClaimedUrl, ClaimedUrls, CommandBar, CommandBarContextSnapshot,
    CommandBarDismiss, CommandBarNativeSize, CommandBarOpenProjection, CommandBarOpenRequest,
    CommandBarPagesSnapshot, CommandBarPanelActive, CommandBarPlugin, CommandBarProjectRoots,
    CommandBarProjector, CommandBarState, CommandBarWorkDirectory, CommandBarWorkSnapshot,
    CommandBarWorkspaceSnapshot, CommandPlugin, CommandToolPlugin, ContributedAgentModels,
    ContributedAgentModes, ContributedCommand, ContributedPage, ContributedPages,
    PendingCommandBarReveal, RegisteredPage, WriteCommandBarRequests,
};
pub use palette_surface::CommandPaletteSurface;
#[cfg(ui)]
pub use ui::{CommandBarPanel, CommandBarUi, CommandPalette, PaletteProps, ResultRow};
pub use vmux_macro::command;

#[doc(hidden)]
pub mod __private {
    #[cfg(host)]
    pub use crate::core::CommandMessageRegistration;
    pub use inventory;
}

extern crate self as vmux_command;

#[cfg(all(host, feature = "host"))]
#[vmux_feature::manifest]
pub struct Feature;

#[cfg(ui)]
mod ui;

mod palette_surface;

#[cfg(host)]
mod core;

#[cfg(all(host, feature = "host"))]
mod driver;

#[cfg(all(host, feature = "host"))]
mod host;
