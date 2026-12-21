#![cfg_attr(
    all(feature = "ui", any(target_os = "ios", target_os = "macos")),
    allow(non_snake_case)
)]

#[cfg(not(target_os = "ios"))]
pub use core::{
    BindCommands, Binding, ChordLookup, ChordMatch, CommandArguments, CommandBinding,
    CommandBindingRegistration, CommandDefinition, CommandDefinitionOps, CommandDispatch,
    CommandInvocation, CommandMcp, CommandMessage, CommandRuntimePlugin, CommandShortcut,
    CommandShortcutsOps, DispatchCommandInvocations, KeyCombo, KeyContext, Keymap, KeymapMut,
    KeymapOps, Modifiers, ReadCommandRequests, ResolvedKey, ResolvedLocale, Shortcut, Source, When,
    WriteCommandBarSnapshots, WriteCommandRequests,
};
#[cfg(all(feature = "host", not(target_os = "ios")))]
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
#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub use ui::{CommandBarPanel, CommandBarUi, CommandPalette, PaletteProps, ResultRow};
pub use vmux_macro::command;

#[doc(hidden)]
pub mod __private {
    #[cfg(not(target_os = "ios"))]
    pub use crate::core::CommandMessageRegistration;
    pub use inventory;
}

extern crate self as vmux_command;

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_feature::manifest]
pub struct Feature;

#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
mod ui;

mod palette_surface;

#[cfg(not(target_os = "ios"))]
mod core;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod driver;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
