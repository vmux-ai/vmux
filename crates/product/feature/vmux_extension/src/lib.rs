#[cfg(feature = "host")]
pub use catalog::OpenManagerRequest;
#[cfg(feature = "host")]
pub use crx::ChromeExtensionId;
#[cfg(feature = "host")]
pub use host::ExtensionPlugin as ExtensionHostPlugin;
#[cfg(feature = "host")]
pub use host::method::{ExtensionMethod, ExtensionMethodPlugin, ExtensionMethodRegistration};
#[cfg(feature = "host")]
pub use install::{ExtensionInstallCompleted, ExtensionInstallRequest};
#[cfg(feature = "host")]
pub use manifest::ExtensionManifest;
#[cfg(any(feature = "tool", feature = "host"))]
pub use tool::ExtensionToolPlugin;
#[cfg(feature = "host")]
pub use vmux_macro::extension_method as method;

pub use core::CorePlugin as ExtensionPlugin;

pub use core::{
    Association, Catalog, CatalogStore, Changed, CleanupCompleted, CleanupRequest, CorePlugin,
    Enabled, Evidence, ExtensionSchedule, ExtensionSet, Grant, GrantBundle, Grants,
    HostPermissions, Icon, Id, Install, InstallBundle, InstallOwner, Installed, LoadCompleted,
    LoadRequest, Loaded, OptionalHostPermissions, OptionalPermissions, Package, PendingInstall,
    Permissions, Pin, Pinned, Popup, PreparedEvidence, PreparedInstallBundle, ProfileId, PublicKey,
    Root, Save, SaveBundle, Seed, SourceHash, State, Ticket, Toggle, Uninstall, UninstallBundle,
    Version, WriteCompleted, WriteError, WriteTaskRequest,
};

extern crate self as vmux_extension;

#[cfg(any(feature = "tool", feature = "host"))]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;
#[cfg(any(feature = "tool", feature = "host"))]
mod tool;

#[cfg(feature = "host")]
mod catalog;
#[cfg(feature = "host")]
mod crx;
#[cfg(feature = "host")]
mod download;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod install;
#[cfg(feature = "host")]
pub mod manifest;
#[cfg(feature = "host")]
pub mod match_pattern;
#[cfg(feature = "host")]
pub mod platform;
#[cfg(feature = "host")]
pub mod protocol;
#[cfg(feature = "host")]
pub mod store;
#[cfg(feature = "host")]
pub mod webstore;

pub mod snapshot;

mod core;

#[cfg(feature = "filesystem")]
pub mod filesystem;
#[cfg(feature = "filesystem")]
pub(crate) mod storage;
