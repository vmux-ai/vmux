#![allow(clippy::type_complexity)]

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use catalog::OpenManagerRequest;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use crx::ChromeExtensionId;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::ExtensionPlugin as ExtensionHostPlugin;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::method::{ExtensionMethod, ExtensionMethodAppExt, ExtensionMethodRegistration};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use install::{ExtensionInstallCompleted, ExtensionInstallRequest};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use manifest::ExtensionManifest;
#[cfg(all(any(feature = "tool", feature = "host"), not(target_os = "ios")))]
pub use tool::ExtensionToolPlugin;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use vmux_macro::extension_method as method;

pub use core::CorePlugin as ExtensionPlugin;

pub use core::{
    Association, Catalog, CatalogStore, Changed, CleanupCompleted, CleanupRequest, CorePlugin,
    Enabled, Evidence, ExtensionSchedule, ExtensionSet, Grant, Grants, HostPermissions, Icon, Id,
    Install, InstallOwner, InstallRequest, Installed, LoadCompleted, LoadRequest, Loaded,
    OptionalHostPermissions, OptionalPermissions, Package, Permissions, Pin, Pinned, Popup,
    PreparedEvidence, ProfileId, PublicKey, Root, Save, Seed, SourceHash, State, Ticket, Toggle,
    Uninstall, Version, WriteCompleted, WriteError, WriteTaskRequest,
};

extern crate self as vmux_extension;

#[cfg(all(any(feature = "tool", feature = "host"), not(target_os = "ios")))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;
#[cfg(all(any(feature = "tool", feature = "host"), not(target_os = "ios")))]
mod tool;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod catalog;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod crx;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod download;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod install;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod manifest;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod match_pattern;
#[cfg(any(feature = "filesystem", all(feature = "host", not(target_os = "ios"))))]
pub mod platform;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod protocol;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod store;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub mod webstore;

pub mod snapshot;

mod core;

#[cfg(feature = "filesystem")]
pub mod filesystem;
