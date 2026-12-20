use serde::{Deserialize, Serialize};
use vmux_feature::settings::SettingsSection;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Preview,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, bevy_ecs::prelude::Resource)]
#[serde(default)]
pub struct GeneralSettings {
    pub auto_update: bool,
    pub update_channel: UpdateChannel,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            auto_update: true,
            update_channel: UpdateChannel::Stable,
        }
    }
}

impl SettingsSection for GeneralSettings {
    const KEY: Option<&'static str> = None;
    const ROOT_KEYS: &'static [&'static str] = &["auto_update", "update_channel"];

    fn is_restricted_agent_path(path: &str) -> bool {
        matches!(path, "auto_update" | "update_channel")
    }

    fn restricted_agent_update(&self, after: &Self) -> bool {
        self.auto_update != after.auto_update || self.update_channel != after.update_channel
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    Light,
    Dark,
    #[default]
    Device,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, bevy_ecs::prelude::Resource)]
#[serde(default)]
pub struct AppearanceSettings {
    pub mode: ColorScheme,
    pub preset: vmux_ui::theme::ThemePreset,
    pub project_icon: vmux_api::avatar::IdenticonVariant,
    pub locale: String,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            mode: ColorScheme::Device,
            preset: vmux_ui::theme::ThemePreset::Default,
            project_icon: vmux_api::avatar::IdenticonVariant::Marble,
            locale: "system".to_string(),
        }
    }
}

impl SettingsSection for AppearanceSettings {
    const KEY: Option<&'static str> = Some("appearance");
}

impl AppearanceSettings {
    pub fn from_disk() -> Self {
        let path = vmux_ecs::profile::ProfilePaths::current().settings();
        vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 4 * 1024 * 1024)
            .map_or_else(|_| Self::default(), |source| Self::from_ron(&source))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, bevy_ecs::prelude::Resource)]
pub struct DefaultShell(pub String);

impl Default for DefaultShell {
    fn default() -> Self {
        Self(std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, bevy_ecs::prelude::Resource)]
pub struct MonospaceFont {
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
}
