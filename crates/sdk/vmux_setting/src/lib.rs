#[cfg(feature = "host")]
pub use host::{
    ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SettingPlugin, Settings,
    SystemAppearance,
};
#[cfg(feature = "host")]
pub use runtime::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, LastSelfWriteHash,
    MonospaceFont, SettingsDefaults, SettingsDocument, SettingsLoadSet, SettingsPatch,
    SettingsPatchApplied, SettingsReloaded, SettingsSaveRequest, SettingsSyncSet, UpdateChannel,
};
#[cfg(feature = "host")]
pub use vmux_manifest::settings::{
    RawRonFields, SettingsPath, SettingsRegistry, SettingsSection, SettingsSectionDescriptor,
    SettingsSectionPlugin, SettingsStore,
};

#[cfg(feature = "host")]
#[vmux_manifest::manifest]
pub struct Feature;

pub mod event;
pub mod state;

#[cfg(feature = "host")]
mod schema;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod runtime;

#[cfg(feature = "host")]
mod host;
