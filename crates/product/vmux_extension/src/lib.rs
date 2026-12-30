#[cfg(feature = "host")]
pub use catalog::OpenManagerRequest;
#[cfg(feature = "host")]
pub use crx::ChromeExtensionId;
#[cfg(feature = "host")]
pub use host::ExtensionHostPlugin;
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

pub use core::{
    Association, CatalogSnapshot, CatalogStore, Changed, CleanupCompleted, CleanupRequest,
    CorePlugin, Enabled, Evidence, ExtensionSchedule, ExtensionSet, Grant, GrantBundle, Grants,
    HostPermissions, Icon, Id, Install, InstallBundle, InstallOwner, Installed, LoadCompleted,
    LoadRequest, Loaded, OptionalHostPermissions, OptionalPermissions, Package, PendingInstall,
    Permissions, Pin, PinBundle, Popup, PreparedEvidence, PreparedInstallBundle, ProfileId,
    ProjectedExtensionsUiState, PublicKey, Root, Save, SaveBundle, Scope, Seed, SourceHash, State,
    Ticket, Toggle, ToggleBundle, Uninstall, UninstallBundle, Version, WriteCompleted, WriteError,
    WriteTaskRequest,
};

#[derive(Clone, Copy, Debug)]
pub struct ExtensionPlugin {
    pub host: bool,
}

impl Default for ExtensionPlugin {
    fn default() -> Self {
        Self { host: true }
    }
}

impl bevy_app::Plugin for ExtensionPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_plugins(CorePlugin);
        #[cfg(feature = "host")]
        if self.host {
            app.add_plugins(ExtensionHostPlugin);
        }
    }
}

extern crate self as vmux_extension;

#[cfg(any(feature = "tool", feature = "host"))]
#[vmux_manifest::manifest("vmux.ron")]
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
