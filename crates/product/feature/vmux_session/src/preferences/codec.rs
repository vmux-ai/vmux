use std::collections::BTreeMap;

use bevy_ecs::prelude::Entity;
use serde::{Deserialize, Serialize};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;

use super::{AgentPreferences, Kind, Selection, SourceUrl};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct StoredSetupReply {
    #[serde(default)]
    pub(crate) label_key: String,
    #[serde(default)]
    pub(crate) value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct StoredOnboarding {
    #[serde(default)]
    pub(crate) schema: u8,
    #[serde(default)]
    pub(crate) agent_id: String,
    #[serde(default)]
    pub(crate) session_id: String,
    #[serde(default)]
    pub(crate) paused: bool,
    #[serde(default)]
    pub(crate) setup_started: bool,
    #[serde(default)]
    pub(crate) replies: Vec<StoredSetupReply>,
    #[serde(default)]
    pub(crate) key_entry_requested: bool,
}

impl Default for StoredOnboarding {
    fn default() -> Self {
        Self {
            schema: 2,
            agent_id: String::new(),
            session_id: String::new(),
            paused: false,
            setup_started: false,
            replies: Vec::new(),
            key_entry_requested: false,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct StoredModel {
    #[serde(default)]
    pub(crate) url: String,
    pub(crate) selected: String,
    #[serde(default)]
    pub(crate) models: Vec<ModelOptionEntry>,
}

impl StoredModel {
    fn capture(selected: &Selection, url: &SourceUrl, models: Vec<ModelOptionEntry>) -> Self {
        Self {
            url: url.0.clone(),
            selected: selected.0.clone(),
            models,
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct StoredMode {
    #[serde(default)]
    pub(crate) url: String,
    pub(crate) selected: String,
    pub(crate) modes: Vec<AcpModeOption>,
}

impl StoredMode {
    fn capture(selected: &Selection, url: &SourceUrl, modes: Vec<AcpModeOption>) -> Self {
        Self {
            url: url.0.clone(),
            selected: selected.0.clone(),
            modes,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct StoredSessionPreferences {
    #[serde(default = "StoredSessionPreferences::default_version")]
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) models: BTreeMap<String, StoredModel>,
    #[serde(default)]
    pub(crate) modes: BTreeMap<String, StoredMode>,
    #[serde(default)]
    pub(crate) onboarding: StoredOnboarding,
}

impl Default for StoredSessionPreferences {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            models: BTreeMap::new(),
            modes: BTreeMap::new(),
            onboarding: StoredOnboarding::default(),
        }
    }
}

impl StoredSessionPreferences {
    pub(crate) const VERSION: u32 = 1;

    fn default_version() -> u32 {
        Self::VERSION
    }
}

impl TryFrom<&[u8]> for StoredSessionPreferences {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let store: Self = ron::from_str(text).map_err(|error| error.to_string())?;
        if store.version != Self::VERSION {
            return Err(format!(
                "unsupported session preferences version: {}",
                store.version
            ));
        }
        Ok(store)
    }
}

impl TryFrom<&StoredSessionPreferences> for Vec<u8> {
    type Error = String;

    fn try_from(store: &StoredSessionPreferences) -> Result<Self, Self::Error> {
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text =
            ron::ser::to_string_pretty(store, pretty).map_err(|error| error.to_string())?;
        text.push('\n');
        let bytes = text.into_bytes();
        if bytes.len() > Content::MAX_BYTES {
            return Err("preference snapshot exceeds the 16 MiB decoder limit".to_string());
        }
        Ok(bytes)
    }
}

#[derive(Clone)]
pub(crate) enum SectionUpdate {
    Models(BTreeMap<String, StoredModel>),
    Modes(BTreeMap<String, StoredMode>),
}

pub(crate) enum Content {
    Models(BTreeMap<String, StoredModel>),
    Modes(BTreeMap<String, StoredMode>),
    Written,
}

impl Content {
    pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;

    pub(crate) fn from_store(kind: Kind, store: StoredSessionPreferences) -> Self {
        match kind {
            Kind::Models => Self::Models(store.models),
            Kind::Modes => Self::Modes(store.modes),
        }
    }
}

impl SectionUpdate {
    pub(super) fn capture(
        preferences: &AgentPreferences<'_, '_>,
        file: Entity,
        kind: Kind,
    ) -> Result<Self, String> {
        let catalog = super::AgentPreferenceCatalog(preferences);
        match kind {
            Kind::Models => {
                let mut rows = BTreeMap::new();
                for (entity, agent, selected, url) in catalog.records(file) {
                    rows.insert(
                        agent.0.clone(),
                        StoredModel::capture(selected, url, catalog.model_options(entity)),
                    );
                }
                Ok(Self::Models(rows))
            }
            Kind::Modes => {
                let mut rows = BTreeMap::new();
                for (entity, agent, selected, url) in catalog.records(file) {
                    rows.insert(
                        agent.0.clone(),
                        StoredMode::capture(selected, url, catalog.mode_options(entity)),
                    );
                }
                Ok(Self::Modes(rows))
            }
        }
    }
}
