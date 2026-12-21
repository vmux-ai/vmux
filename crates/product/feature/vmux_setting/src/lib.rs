#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::{
    ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SettingToolPlugin, Settings,
    SettingsPlugin, SystemAppearance,
};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use runtime::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, LastSelfWriteHash,
    MonospaceFont, SettingsDefaults, SettingsDocument, SettingsLoadSet, SettingsPatch,
    SettingsReloaded, SettingsRuntimePlugin, SettingsSaveRequest, SettingsSparseCodec,
    SettingsSyncSet, UpdateChannel,
};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use vmux_feature::settings::{
    RawRonFields, SettingsPath, SettingsRegistry, SettingsSection, SettingsSectionDescriptor,
    SettingsSectionPlugin,
};

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
pub mod state;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod schema;

#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod runtime;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
