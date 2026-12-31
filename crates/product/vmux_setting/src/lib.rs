#[cfg(feature = "feature-flags")]
pub use feature_flags::FeaturePagePlugin;
#[cfg(feature = "host")]
pub use host::{
    CaptureToolPlugin, ColorSchemeChanged, FlagToolPlugin, RecordStartRequest, RecordStartResponse,
    RecordStopRequest, RecordStopResponse, RecordingInfo, ResolvedColorScheme, ResolvedScheme,
    ScreenshotImage, ScreenshotRequest, ScreenshotResponse, SettingPlugin, SettingToolPlugin,
    Settings, SettingsFlagsPlugin, SystemAppearance,
};
#[cfg(feature = "host")]
pub use runtime::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, LastSelfWriteHash,
    MonospaceFont, RecordingSettings, SettingsDefaults, SettingsDocument, SettingsLoadSet,
    SettingsPatch, SettingsReloaded, SettingsRuntimePlugin, SettingsSaveRequest, SettingsSyncSet,
    UpdateChannel,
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
