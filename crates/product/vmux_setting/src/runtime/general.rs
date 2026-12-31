use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use vmux_api::avatar::IdenticonVariant;
pub use vmux_contract::ColorScheme;
use vmux_manifest::settings::SettingsSection;
pub use vmux_manifest::settings::{DefaultShell, MonospaceFont};
use vmux_path::EnvText;
use vmux_ui::theme::ThemePreset;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Preview,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, bevy_ecs::prelude::Component)]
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

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, bevy_ecs::prelude::Component)]
#[serde(default)]
pub struct AppearanceSettings {
    pub mode: ColorScheme,
    pub preset: ThemePreset,
    pub project_icon: IdenticonVariant,
    pub locale: String,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            mode: ColorScheme::Device,
            preset: ThemePreset::Default,
            project_icon: IdenticonVariant::Marble,
            locale: "system".to_string(),
        }
    }
}

impl SettingsSection for AppearanceSettings {
    const KEY: Option<&'static str> = Some("appearance");
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Component)]
#[serde(default)]
pub struct RecordingSettings {
    pub output_dir: Option<String>,
}

impl SettingsSection for RecordingSettings {
    const KEY: Option<&'static str> = Some("recording");

    fn is_restricted_agent_path(path: &str) -> bool {
        path == "recording" || path.starts_with("recording.")
    }

    fn restricted_agent_update(&self, after: &Self) -> bool {
        self != after
    }
}

pub(super) struct ProcessDefaultShell;

impl From<ProcessDefaultShell> for DefaultShell {
    fn from(_: ProcessDefaultShell) -> Self {
        Self(
            EnvText::from("SHELL")
                .0
                .unwrap_or_else(|| Self::default().0),
        )
    }
}
