use std::collections::BTreeMap;

use bevy_ecs::prelude::Entity;
use serde::{Deserialize, Serialize};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;

use super::{AgentPreferences, Kind, Selection, SourceUrl};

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

pub(crate) enum Content {
    Models(BTreeMap<String, StoredModel>),
    Modes(BTreeMap<String, StoredMode>),
    Written,
}

impl Content {
    pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;

    pub(crate) fn decode(kind: Kind, bytes: &[u8]) -> Result<Self, String> {
        match kind {
            Kind::Models => serde_json::from_slice(bytes)
                .map(Self::Models)
                .map_err(|error| error.to_string()),
            Kind::Modes => serde_json::from_slice(bytes)
                .map(Self::Modes)
                .map_err(|error| error.to_string()),
        }
    }

    pub(crate) fn empty(kind: Kind) -> Self {
        match kind {
            Kind::Models => Self::Models(BTreeMap::new()),
            Kind::Modes => Self::Modes(BTreeMap::new()),
        }
    }
}

impl AgentPreferences<'_, '_> {
    pub(super) fn encode(&self, file: Entity, kind: Kind) -> Result<Vec<u8>, String> {
        let bytes = match kind {
            Kind::Models => {
                let mut rows = BTreeMap::new();
                for (entity, agent, selected, url) in self.records(file) {
                    rows.insert(
                        agent.0.clone(),
                        StoredModel::capture(selected, url, self.model_options(entity)),
                    );
                }
                serde_json::to_vec_pretty(&rows).map_err(|error| error.to_string())
            }
            Kind::Modes => {
                let mut rows = BTreeMap::new();
                for (entity, agent, selected, url) in self.records(file) {
                    rows.insert(
                        agent.0.clone(),
                        StoredMode::capture(selected, url, self.mode_options(entity)),
                    );
                }
                serde_json::to_vec_pretty(&rows).map_err(|error| error.to_string())
            }
        }?;
        if bytes.len() > Content::MAX_BYTES {
            return Err("preference snapshot exceeds the 16 MiB decoder limit".to_string());
        }
        Ok(bytes)
    }
}
