#![allow(clippy::type_complexity)]

#[cfg(all(host, feature = "host"))]
pub use catalog::OpenManagerRequest;
#[cfg(all(host, feature = "host"))]
pub use crx::ChromeExtensionId;
#[cfg(all(host, feature = "host"))]
pub use host::ExtensionPlugin as ExtensionHostPlugin;
#[cfg(all(host, feature = "host"))]
pub use host::method::{ExtensionMethod, ExtensionMethodRegistration};
#[cfg(all(host, feature = "host"))]
pub use install::{ExtensionInstallCompleted, ExtensionInstallRequest};
#[cfg(all(host, any(feature = "tool", feature = "host")))]
pub use tool::ExtensionToolPlugin;
#[cfg(all(host, feature = "host"))]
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

#[cfg(all(host, feature = "host"))]
#[doc(hidden)]
pub mod __private {
    pub use inventory;
}

extern crate self as vmux_extension;

#[cfg(all(host, any(feature = "tool", feature = "host")))]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;
#[cfg(all(host, any(feature = "tool", feature = "host")))]
mod tool;

#[cfg(all(host, feature = "host"))]
mod catalog;
#[cfg(all(host, feature = "host"))]
mod crx;
#[cfg(all(host, feature = "host"))]
mod download;
#[cfg(all(host, feature = "host"))]
mod host;
#[cfg(all(host, feature = "host"))]
mod install;
#[cfg(all(host, feature = "host"))]
pub mod match_pattern;
#[cfg(all(host, feature = "host"))]
pub mod protocol;
#[cfg(all(host, feature = "host"))]
pub mod store;
#[cfg(all(host, feature = "host"))]
pub mod webstore;

pub mod snapshot;

mod core;

#[cfg(any(feature = "filesystem", all(host, feature = "host")))]
pub mod driver;

#[cfg(feature = "filesystem")]
pub mod filesystem;
