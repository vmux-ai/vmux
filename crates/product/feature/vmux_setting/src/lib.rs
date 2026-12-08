#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::new_ret_no_self
)]

#[cfg(host)]
pub use core::{
    AcpAgentConfig, ActivateSpaceProject, AgentSettings, AppSettings, AppSettingsMut,
    AppSettingsOps, AppSettingsProjectsMut, AppSettingsSparse, AppearanceSettings,
    AssociateKnownProject, AutoRejectCookiesSetting, BookmarkDefaults, BookmarkFolderSettings,
    BrowserSettings, ColorScheme, DirSource, ForgetSpaceProject, KeyComboDef, KnownProject,
    KnownProjectCheckout, KnownProjectId, KnownProjectLabel, KnownProjectOrder, KnownProjectPath,
    RememberSpaceProject, RenameKnownProject, SearchEngineSetting, SettingsLoadSet,
    SettingsPolicyPlugin, SettingsPolicySet, SettingsReloaded, SettingsRuntimePlugin,
    SettingsSaveRequest, ShortcutDef, ShortcutEntry, ShortcutSettings, SpaceActiveProject,
    SpaceBindingCheckout, SpaceBindingOrder, SpaceBindingProject, SpaceBindingTarget,
    SpaceOverrides, SpaceProject, SpaceProjectBinding, SpaceSetting, SpaceSettingKey,
    SpaceSettings, SpaceStartupUrl, StartupDir, TerminalSettings, TerminalTheme, UpdateChannel,
};
#[cfg(all(host, feature = "host"))]
pub use host::{
    ColorSchemeChanged, ResolvedColorScheme, ResolvedScheme, SettingToolPlugin, Settings,
    SettingsPlugin, SystemAppearance,
};
pub use state::{EXPLORER_DEFAULT_WIDTH, EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH};

#[cfg(feature = "host")]
#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod event;
pub mod state;
#[cfg(host)]
pub mod themes;

#[cfg(host)]
mod schema;

#[cfg(ui)]
pub mod ui;

#[cfg(host)]
mod core;
#[cfg(host)]
mod driver;

#[cfg(all(host, feature = "host"))]
mod host;
