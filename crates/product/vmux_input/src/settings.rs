use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use vmux_manifest::settings::SettingsSection;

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
