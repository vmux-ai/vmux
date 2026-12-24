#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(feature = "host")]
pub use host::{
    ColorSchemeChanged, FlagToolPlugin, ResolvedColorScheme, ResolvedScheme, SettingToolPlugin,
    Settings, SettingsFlagsPlugin, SettingsPlugin, SystemAppearance,
};
#[cfg(feature = "host")]
pub use runtime::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, LastSelfWriteHash,
    MonospaceFont, SettingsDefaults, SettingsDocument, SettingsLoadSet, SettingsPatch,
    SettingsReloaded, SettingsRuntimePlugin, SettingsSaveRequest, SettingsSparseCodec,
    SettingsSyncSet, UpdateChannel,
};
#[cfg(feature = "host")]
pub use vmux_feature::settings::{
    RawRonFields, SettingsPath, SettingsRegistry, SettingsSection, SettingsSectionDescriptor,
    SettingsSectionPlugin,
};

#[cfg(feature = "host")]
#[vmux_feature::manifest]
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
