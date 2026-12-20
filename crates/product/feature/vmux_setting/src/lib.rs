#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(all(host, feature = "host"))]
pub use host::{
    ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SettingToolPlugin, Settings,
    SettingsPlugin, SystemAppearance,
};
#[cfg(host)]
pub use runtime::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, LastSelfWriteHash,
    MonospaceFont, SettingsDefaults, SettingsDocument, SettingsLoadSet, SettingsPatch,
    SettingsReloaded, SettingsRuntimePlugin, SettingsSaveRequest, SettingsSparseEncoder,
    SettingsSyncSet, UpdateChannel,
};
#[cfg(host)]
pub use vmux_feature::settings::{
    RawRonFields, SettingsPath, SettingsRegistry, SettingsSection, SettingsSectionDescriptor,
    SettingsSectionPlugin,
};

#[cfg(all(host, feature = "host"))]
#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
pub mod state;

#[cfg(host)]
mod schema;

#[cfg(ui)]
pub mod ui;

#[cfg(host)]
mod runtime;

#[cfg(all(host, feature = "host"))]
mod host;
