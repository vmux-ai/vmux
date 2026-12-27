#[cfg(feature = "feature-flags")]
pub use feature_flags::FeaturePagePlugin;
#[cfg(feature = "host")]
pub use host::{
    ColorSchemeChanged, FlagToolPlugin, ResolvedColorScheme, ResolvedScheme, SettingPlugin,
    SettingToolPlugin, Settings, SettingsFlagsPlugin, SystemAppearance,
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
    SettingsSectionPlugin, SettingsStore,
};

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
#[cfg(feature = "feature-flags")]
pub mod feature_flags;
pub mod state;

#[cfg(feature = "host")]
mod schema;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod runtime;

#[cfg(feature = "host")]
mod host;
