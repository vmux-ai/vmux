#![cfg_attr(feature = "ui", allow(non_snake_case))]

pub use core::{
    BindCommands, Binding, ChordLookup, ChordMatch, CommandBindingPlugin,
    CommandBindingRegistration, CommandDefinition, CommandDispatch, CommandInvocation, CommandMcp,
    CommandMessage, CommandMessageBinding, CommandMessagePlugin, CommandMessageRegistration,
    CommandRuntimePlugin, CommandShortcut, DispatchCommandInvocations, KeyCombo, KeyContext,
    Keymap, KeymapTable, KeymapView, LocalizedCommandName, Modifiers, ReadCommandRequests,
    ResolvedKey, ResolvedLocale, Shortcut, Source, When, WriteCommandBarSnapshots,
    WriteCommandRequests,
};
#[cfg(feature = "host")]
pub use host::{
    AgentInvokeCommand, ClaimedUrl, CommandBar, CommandBarContextSnapshot, CommandBarDismiss,
    CommandBarNativeSize, CommandBarOpenProjection, CommandBarOpenRequest, CommandBarPagesSnapshot,
    CommandBarPanelActive, CommandBarPlugin, CommandBarProjectRoots, CommandBarProjector,
    CommandBarState, CommandBarWorkDirectory, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
    CommandPlugin, CommandToolPlugin, ContributedAgentModels, ContributedAgentModes,
    ContributedCommand, ContributedPage, ContributedPromptUrl, PendingCommandBarReveal,
    RegisteredPage, WriteCommandBarRequests,
};
pub use palette_surface::CommandPaletteSurface;
#[cfg(feature = "ui")]
pub use ui::{CommandBarPanel, CommandBarUi, CommandPalette, PaletteProps, ResultRow};
pub use vmux_macro::command;

#[doc(hidden)]
pub mod __private {
    pub use crate::core::CommandMessageRegistration;
    pub use serde_json;
}

extern crate self as vmux_command;

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub struct Feature;

#[cfg(feature = "ui")]
mod ui;

mod palette_surface;

mod core;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod storage;
