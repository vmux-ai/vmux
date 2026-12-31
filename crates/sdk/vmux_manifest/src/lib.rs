extern crate self as vmux_manifest;

#[cfg(feature = "manifest")]
pub use binding::{
    BindingError, CommandBindingRegistration, PageBinding, PageBindingRegistration,
    ValidPageBinding,
};
#[cfg(feature = "ecs")]
pub use binding::{BindingPlugin, RegisteredCommandBinding, RegisteredPageBinding};
#[cfg(feature = "ecs")]
pub use cli::{CliCommandParseError, CliCommandPlugin, CliCommandRegistration};
#[cfg(feature = "ecs")]
pub use host_contract::{
    BrowserOpenRequest, CommandBar, CommandBarContribution, CommandBarEmitReady,
    CommandBarFocusRequested, CommandBarNativeOverlay, CommandBarNativeSize, CommandBarPanelActive,
    CommandBarPanelFocused, CommandBarQueryChanged, CommandBarSet, CommandBarVisitedUrl,
    CommandBarWindowed, ContributedCommandChosen, ContributionActivated, EffectiveStartupUrl,
    HostsLauncher, LauncherDismissRequest, OverlayShownInline, PendingCommandBarReveal,
    RendersLauncherPanel, RestoreKeyboardToStack,
};
#[cfg(feature = "ecs")]
pub use registry::RegistryPlugin;
#[cfg(feature = "ecs")]
pub use vmux_macro::cli_command;
#[cfg(feature = "manifest")]
pub use vmux_macro::feature_manifest as manifest;

#[cfg(feature = "manifest")]
mod binding;
#[cfg(feature = "manifest")]
pub mod cli;
#[cfg(feature = "command")]
pub mod command;
#[cfg(feature = "ecs")]
mod composition;
#[cfg(feature = "ecs")]
mod host_contract;
#[cfg(feature = "hosting")]
pub mod hosting;
#[cfg(feature = "manifest")]
pub mod manifest;
#[cfg(feature = "manifest")]
mod metadata;
#[cfg(feature = "manifest")]
mod page_binding;
#[cfg(feature = "ecs")]
mod registry;
#[cfg(feature = "ecs")]
pub mod settings;
#[cfg(feature = "manifest")]
pub mod __private {
    #[cfg(feature = "ecs")]
    pub use bevy_ecs::component::{Component, Mutable, StorageType};
    #[cfg(feature = "ecs")]
    pub use vmux_ecs::cli::{CliArgValue, CliArgValues, CliFlag, CliInvocation};
}
