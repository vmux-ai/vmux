use bevy_ecs::prelude::*;
use vmux_api::command_bar::{AgentModels, AgentModes};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;

use super::AgentPreferences;
use super::state::{Kind, Selection, SourceUrl};
use crate::AgentId;

impl AgentPreferences<'_, '_> {
    pub(crate) fn records(&self, file: Entity) -> Vec<(Entity, &AgentId, &Selection, &SourceUrl)> {
        let mut records = Vec::new();
        for (entity, parent, agent, selected, url) in &self.entries {
            if parent.parent() == file {
                records.push((entity, agent, selected, url));
            }
        }
        records
    }

    fn options(&self, entity: Entity) -> Vec<Entity> {
        let mut ordered = Vec::new();
        for (option, parent, _, _, _, order, _) in &self.options {
            if parent.parent() == entity {
                ordered.push((order.0, option));
            }
        }
        ordered.sort_unstable_by_key(|(order, _)| *order);
        let mut entities = Vec::with_capacity(ordered.len());
        for (_, entity) in ordered {
            entities.push(entity);
        }
        entities
    }

    pub(crate) fn model_options(&self, entity: Entity) -> Vec<ModelOptionEntry> {
        let mut result = Vec::new();
        for option in self.options(entity) {
            let Ok((_, _, id, name, description, _, _)) = self.options.get(option) else {
                continue;
            };
            result.push(ModelOptionEntry {
                id: id.0.clone(),
                name: name.as_str().to_string(),
                description: description.0.clone(),
            });
        }
        result
    }

    pub(crate) fn mode_options(&self, entity: Entity) -> Vec<AcpModeOption> {
        let mut result = Vec::new();
        for option in self.options(entity) {
            let Ok((_, _, id, name, description, _, described)) = self.options.get(option) else {
                continue;
            };
            result.push(AcpModeOption {
                id: id.0.clone(),
                name: name.as_str().to_string(),
                description: described.then(|| description.0.clone()),
            });
        }
        result
    }

    pub fn model_catalogs(&self) -> Vec<AgentModels> {
        let Some(file) = self.file(Kind::Models) else {
            return Vec::new();
        };
        let mut result = Vec::new();
        for (entity, agent, selected, url) in self.records(file) {
            let models = self.model_options(entity);
            if url.0.is_empty() || models.is_empty() {
                continue;
            }
            result.push(AgentModels {
                agent_key: agent.0.clone(),
                url: url.0.clone(),
                selected: selected.0.clone(),
                models,
            });
        }
        result.sort_by(|a, b| a.agent_key.cmp(&b.agent_key));
        result
    }

    pub fn mode_catalogs(&self) -> Vec<AgentModes> {
        let Some(file) = self.file(Kind::Modes) else {
            return Vec::new();
        };
        let mut result = Vec::new();
        for (entity, agent, selected, url) in self.records(file) {
            let modes = self.mode_options(entity);
            if url.0.is_empty() || modes.is_empty() {
                continue;
            }
            result.push(AgentModes {
                agent_key: agent.0.clone(),
                url: url.0.clone(),
                selected: selected.0.clone(),
                modes,
            });
        }
        result.sort_by(|a, b| a.agent_key.cmp(&b.agent_key));
        result
    }
}
