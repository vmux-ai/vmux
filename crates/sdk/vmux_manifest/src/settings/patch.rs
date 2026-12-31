use bevy_ecs::prelude::{Component, Entity, EntityEvent, Message, SystemSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use vmux_api::avatar::IdenticonVariant;
use vmux_api::json::JsonValue;
use vmux_api::theme::ThemePreset;
use vmux_ecs::ColorScheme;

use super::{SettingsDocument, SettingsPath, SettingsPathStep, SettingsRegistry, SettingsSection};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSyncSet {
    Pull,
    Push,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPatch {
    pub path: String,
    pub value: Value,
    pub from_agent: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsPatchApplied;

impl TryFrom<(&SettingsRegistry, &mut SettingsDocument, SettingsPatch)> for SettingsPatchApplied {
    type Error = String;

    fn try_from(
        (registry, document, patch): (&SettingsRegistry, &mut SettingsDocument, SettingsPatch),
    ) -> Result<Self, Self::Error> {
        let parsed = SettingsPath::try_from(patch.path.as_str()).map_err(|e| e.to_string())?;
        if patch.from_agent
            && registry
                .entries
                .iter()
                .any(|entry| (entry.is_restricted_path)(&patch.path))
        {
            return Err(format!(
                "update_settings: {} can only be changed in Settings",
                patch.path
            ));
        }
        let mut candidate = SettingsDocument::try_from((&parsed, &*document, patch.value))
            .map_err(|e| e.to_string())?
            .values;
        if let Some(SettingsPathStep::Field(top_key)) = parsed.0.first() {
            let top_key = top_key.as_str();
            for entry in &registry.entries {
                let owns = match entry.key {
                    Some(owned) => owned == top_key,
                    None => entry.root_keys.contains(&top_key),
                };
                if !owns {
                    continue;
                }
                (entry.validate_and_normalize)(&mut candidate, &patch.path)
                    .map_err(|e| e.to_string())?;
                if patch.from_agent && (entry.restricted_update)(&document.values, &candidate) {
                    return Err(format!(
                        "update_settings: {} can only be changed in Settings",
                        patch.path
                    ));
                }
            }
        }
        document.values = candidate;
        document.pending_push = true;
        Ok(Self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Component)]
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

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct CheckForUpdatesRequest;

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ApplyValueRequest {
    #[event_target]
    pub entity: Entity,
    pub path: String,
    pub value: JsonValue,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct EditDraftRequest {
    #[event_target]
    pub entity: Entity,
    pub path: String,
    pub draft: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct FilterQueryRequest {
    #[event_target]
    pub entity: Entity,
    pub query: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ResetValueRequest {
    #[event_target]
    pub entity: Entity,
    pub path: String,
}
