extern crate self as vmux_feature;

#[cfg(feature = "manifest")]
pub use binding::{
    BindingError, CommandBindingRegistration, FeaturePageBinding, PageBindingRegistration,
};
#[cfg(feature = "ecs")]
pub use binding::{FeatureBindingPlugin, RegisteredCommandBinding, RegisteredPageBinding};
#[cfg(feature = "ecs")]
pub use cli::{CliCommandParseError, CliCommandPlugin, CliCommandRegistration};
#[cfg(feature = "ecs")]
pub use vmux_macro::cli_command;
#[cfg(feature = "manifest")]
pub use vmux_macro::feature_manifest as manifest;

#[cfg(feature = "ecs")]
pub use flag_gate::{
    FlagGatedSurface, GatedSurfaceKind, ManifestCapabilityGate, ManifestFlagDefinition,
    ManifestFlagGatePlugin, ManifestFlagGateSet, ManifestGateIndex, ManifestGates,
};
#[cfg(feature = "ecs")]
pub use registry::RegistryPlugin;

#[cfg(all(feature = "page", not(target_os = "ios")))]
mod access;
pub mod administration;
#[cfg(feature = "manifest")]
mod binding;
#[cfg(feature = "manifest")]
pub mod cli;
#[cfg(feature = "command")]
pub mod command;
#[cfg(feature = "ecs")]
mod composition;
#[cfg(feature = "ecs")]
pub mod flag_gate;
#[cfg(all(feature = "page", not(target_os = "ios")))]
mod host;
#[cfg(feature = "hosting")]
pub mod hosting;
#[cfg(feature = "manifest")]
pub mod manifest;
#[cfg(feature = "manifest")]
mod metadata;
#[cfg(feature = "manifest")]
mod page_binding;
#[cfg(feature = "page")]
pub mod registration;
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
#[cfg(feature = "page")]
pub mod state;
#[cfg(feature = "page")]
mod ui;
