use bevy_ecs::prelude::Component;

pub use policy::{
    ActivateSpaceProject, AssociateKnownProject, ForgetSpaceProject, KnownProject,
    KnownProjectCheckout, KnownProjectId, KnownProjectLabel, KnownProjectOrder, KnownProjectPath,
    RememberSpaceProject, RenameKnownProject, SettingsPolicyPlugin, SettingsPolicySet,
    SpaceActiveProject, SpaceBindingCheckout, SpaceBindingOrder, SpaceBindingProject,
    SpaceBindingTarget, SpaceProjectBinding, SpaceSetting, SpaceSettingKey, SpaceSettings,
    SpaceStartupUrl,
};
pub use runtime::{
    AcpAgentConfig, AgentSettings, AppSettings, AppSettingsMut, AppSettingsOps,
    AppSettingsProjectsMut, AppSettingsSparse, AppearanceSettings, BookmarkDefaults,
    BookmarkFolderSettings, BrowserSettings, ColorScheme, DirSource, KeyComboDef, SettingsLoadSet,
    SettingsReloaded, SettingsRuntimePlugin, SettingsSaveRequest, ShortcutDef, ShortcutEntry,
    ShortcutSettings, SpaceOverrides, SpaceProject, StartupDir, TerminalSettings, TerminalTheme,
    UpdateChannel,
};

pub(crate) mod policy;
pub(crate) mod runtime;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SearchEngineSetting(pub String);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoRejectCookiesSetting(pub bool);
