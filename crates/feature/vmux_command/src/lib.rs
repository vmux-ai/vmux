#![cfg_attr(ui, allow(non_snake_case))]

#[cfg(host)]
pub use core::{
    BindCommands, Binding, CommandBinding, CommandBindingRegistration, CommandDefinition,
    CommandDispatch, CommandInvocation, CommandMcp, CommandRuntimePlugin, CommandShortcut,
    DispatchCommandInvocations, KeyCombo, KeyContext, Keymap, Modifiers, ReadCommandRequests,
    ResolvedKey, ResolvedLocale, Shortcut, Source, When, WriteCommandBarSnapshots,
    WriteCommandRequests,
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
pub use ui::{CommandBarPanel, CommandPalette, PaletteProps, ResultRow, use_command_bar_ui};
pub use vmux_macro::command;

#[doc(hidden)]
pub mod __private {
    #[cfg(host)]
    pub use crate::core::CommandMessageRegistration;
    pub use inventory;
}

extern crate self as vmux_command;

#[cfg(all(host, feature = "host"))]
pub(crate) struct Feature;

#[cfg(all(host, feature = "host"))]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

#[cfg(ui)]
mod ui;

mod palette_surface;

#[cfg(host)]
mod core;

#[cfg(all(host, feature = "host"))]
mod driver;

#[cfg(all(host, feature = "host"))]
mod host;
