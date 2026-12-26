use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::{AgentModels, AgentModes};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;

use super::model::AgentId;
use vmux_ecs::{Active, Cwd, Description, OperationError, Order, Revision};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModelSelectionSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProfileSet;

#[derive(Component)]
pub struct Root;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Models,
    Modes,
}

#[derive(Component)]
pub struct File {
    pub pending: Option<Entity>,
    pub retry_allowed: bool,
    pub next_order: u32,
}

#[derive(Component)]
pub struct FilePath(pub PathBuf);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Ready;

#[derive(Component)]
pub struct Preference;

#[derive(Component, Default)]
pub struct Selection(pub String);

#[derive(Component, Default)]
pub struct SourceUrl(pub String);

#[derive(Component)]
pub struct Choice;

#[derive(Component)]
pub struct OptionId(pub String);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Described;

#[derive(Component)]
pub struct Queued {
    pub consumed: bool,
}

#[derive(Message)]
pub struct ProfileRequested(pub PathBuf);

#[derive(Message)]
pub struct RetryPreferences {
    pub kind: Kind,
}

#[derive(Component, Message, Clone)]
pub struct RememberModel {
    pub agent_id: String,
    pub model_id: String,
}

#[derive(Component, Message, Clone)]
pub struct RememberMode {
    pub agent_id: String,
    pub mode_id: String,
}

#[derive(Component, Message, Clone)]
pub struct RememberModels {
    pub agent_id: String,
    pub url: String,
    pub selected: String,
    pub models: Vec<ModelOptionEntry>,
}

#[derive(Component, Message, Clone)]
pub struct RememberModes {
    pub agent_id: String,
    pub url: String,
    pub selected: String,
    pub modes: Vec<AcpModeOption>,
}

#[derive(SystemParam)]
pub struct AgentPreferences<'w, 's> {
    pub failures: Query<'w, 's, &'static OperationError, With<File>>,
    pub roots: Query<'w, 's, (Entity, Ref<'static, Active>, &'static Cwd), With<Root>>,
    pub files: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Kind,
            Ref<'static, Revision>,
            Option<Ref<'static, Ready>>,
        ),
        With<File>,
    >,
    pub entries: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static AgentId,
            &'static Selection,
            &'static SourceUrl,
        ),
        With<Preference>,
    >,
    pub options: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static OptionId,
            &'static Name,
            &'static Description,
            &'static Order,
            Has<Described>,
        ),
        With<Choice>,
    >,
}

impl AgentPreferences<'_, '_> {
    pub fn profile_matches(&self, directory: &Path) -> bool {
        self.roots
            .single()
            .is_ok_and(|(_, _, cwd)| cwd.0 == directory)
    }

    pub fn file(&self, kind: Kind) -> Option<Entity> {
        let root = self.roots.single().ok().map(|(entity, _, _)| entity)?;
        for (entity, parent, candidate, _, _) in &self.files {
            if *candidate == kind && parent.parent() == root {
                return Some(entity);
            }
        }
        None
    }

    pub fn ready(&self, kind: Kind) -> bool {
        self.file(kind)
            .and_then(|file| self.files.get(file).ok())
            .is_some_and(|(_, _, _, _, ready)| ready.is_some())
    }

    pub fn load_error(&self, kind: Kind) -> Option<(Entity, &str)> {
        let file = (!self.ready(kind)).then(|| self.file(kind)).flatten()?;
        Some((file, self.failures.get(file).ok()?.0.as_str()))
    }

    pub fn changed(&self, kind: Kind) -> bool {
        let Some(file) = self.file(kind) else {
            return false;
        };
        let Ok((_, parent, _, revision, ready)) = self.files.get(file) else {
            return false;
        };
        revision.is_changed()
            || ready.is_some_and(|ready| ready.is_changed())
            || self
                .roots
                .get(parent.parent())
                .is_ok_and(|(_, active, _)| active.is_changed())
    }

    pub fn model(&self, agent: &str) -> Option<&str> {
        self.selected(Kind::Models, agent)
    }

    pub fn mode(&self, agent: &str) -> Option<&str> {
        self.selected(Kind::Modes, agent)
    }

    pub fn model_catalogs(&self) -> Vec<AgentModels> {
        AgentPreferenceCatalog(self).model_catalogs()
    }

    pub fn mode_catalogs(&self) -> Vec<AgentModes> {
        AgentPreferenceCatalog(self).mode_catalogs()
    }

    pub fn file_models(&self, file: Entity) -> Vec<AgentModels> {
        let catalog = AgentPreferenceCatalog(self);
        let mut rows = Vec::new();
        for (entity, agent, selected, url) in catalog.records(file) {
            rows.push(AgentModels {
                agent_key: agent.0.clone(),
                url: url.0.clone(),
                selected: selected.0.clone(),
                models: catalog.model_options(entity),
            });
        }
        rows
    }

    pub fn file_modes(&self, file: Entity) -> Vec<AgentModes> {
        let catalog = AgentPreferenceCatalog(self);
        let mut rows = Vec::new();
        for (entity, agent, selected, url) in catalog.records(file) {
            rows.push(AgentModes {
                agent_key: agent.0.clone(),
                url: url.0.clone(),
                selected: selected.0.clone(),
                modes: catalog.mode_options(entity),
            });
        }
        rows
    }

    fn selected(&self, kind: Kind, agent: &str) -> Option<&str> {
        let file = self.file(kind)?;
        if !self.ready(kind) {
            return None;
        }
        for (_, parent, id, selection, _) in &self.entries {
            if parent.parent() == file && id.0 == agent {
                return Some(&selection.0);
            }
        }
        None
    }
}

struct AgentPreferenceCatalog<'a, 'w, 's>(&'a AgentPreferences<'w, 's>);

impl<'a> AgentPreferenceCatalog<'a, '_, '_> {
    fn records(&self, file: Entity) -> Vec<(Entity, &'a AgentId, &'a Selection, &'a SourceUrl)> {
        let mut records = Vec::new();
        for (entity, parent, agent, selected, url) in &self.0.entries {
            if parent.parent() == file {
                records.push((entity, agent, selected, url));
            }
        }
        records
    }

    fn options(&self, entity: Entity) -> Vec<Entity> {
        let mut ordered = Vec::new();
        for (option, parent, _, _, _, order, _) in &self.0.options {
            if parent.parent() == entity {
                ordered.push((order.0, option));
            }
        }
        ordered.sort_unstable_by_key(|(order, _)| *order);
        ordered.into_iter().map(|(_, entity)| entity).collect()
    }

    fn model_options(&self, entity: Entity) -> Vec<ModelOptionEntry> {
        let mut result = Vec::new();
        for option in self.options(entity) {
            let Ok((_, _, id, name, description, _, _)) = self.0.options.get(option) else {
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

    fn mode_options(&self, entity: Entity) -> Vec<AcpModeOption> {
        let mut result = Vec::new();
        for option in self.options(entity) {
            let Ok((_, _, id, name, description, _, described)) = self.0.options.get(option) else {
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

    fn model_catalogs(&self) -> Vec<AgentModels> {
        let Some(file) = self.0.file(Kind::Models) else {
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

    fn mode_catalogs(&self) -> Vec<AgentModes> {
        let Some(file) = self.0.file(Kind::Modes) else {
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
