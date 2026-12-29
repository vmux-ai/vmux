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
        self.roots.single().is_ok_and(|r| r.2.0 == directory)
    }

    pub fn file(&self, kind: Kind) -> Option<Entity> {
        let r = self.roots.single().ok()?.0;
        self.files
            .iter()
            .find_map(|f| (*f.2 == kind && f.1.parent() == r).then_some(f.0))
    }

    pub fn ready(&self, kind: Kind) -> bool {
        self.file(kind)
            .is_some_and(|f| self.files.get(f).is_ok_and(|r| r.4.is_some()))
    }

    pub fn load_error(&self, kind: Kind) -> Option<(Entity, &str)> {
        let file = (!self.ready(kind)).then(|| self.file(kind)).flatten()?;
        Some((file, self.failures.get(file).ok()?.0.as_str()))
    }

    pub fn changed(&self, kind: Kind) -> bool {
        let r = self.file(kind).and_then(|f| self.files.get(f).ok());
        r.is_some_and(|r| {
            r.3.is_changed()
                || r.4.is_some_and(|x| x.is_changed())
                || self.roots.get(r.1.parent()).is_ok_and(|x| x.1.is_changed())
        })
    }

    pub fn model(&self, agent: &str) -> Option<&str> {
        self.selected(Kind::Models, agent)
    }

    pub fn mode(&self, agent: &str) -> Option<&str> {
        self.selected(Kind::Modes, agent)
    }

    pub fn model_catalogs(&self) -> Vec<AgentModels> {
        let file = self.file(Kind::Models);
        let mut out = file.map_or_else(Vec::new, |f| self.file_models(f));
        out.retain(|r| !r.url.is_empty() && !r.models.is_empty());
        out.sort_by(|a, b| a.agent_key.cmp(&b.agent_key));
        out
    }

    pub fn mode_catalogs(&self) -> Vec<AgentModes> {
        let file = self.file(Kind::Modes);
        let mut out = file.map_or_else(Vec::new, |f| self.file_modes(f));
        out.retain(|r| !r.url.is_empty() && !r.modes.is_empty());
        out.sort_by(|a, b| a.agent_key.cmp(&b.agent_key));
        out
    }

    pub fn file_models(&self, file: Entity) -> Vec<AgentModels> {
        let mut rows = Vec::new();
        for (entity, _, a, s, u) in self.entries.iter().filter(|e| e.1.parent() == file) {
            let mut models = Vec::new();
            for (id, n, d, _) in self.options(entity) {
                models.push(ModelOptionEntry {
                    id: id.0.clone(),
                    name: n.as_str().into(),
                    description: d.0.clone(),
                });
            }
            rows.push(AgentModels {
                agent_key: a.0.clone(),
                url: u.0.clone(),
                selected: s.0.clone(),
                models,
            });
        }
        rows
    }

    pub fn file_modes(&self, file: Entity) -> Vec<AgentModes> {
        let mut rows = Vec::new();
        for (entity, _, a, s, u) in self.entries.iter().filter(|e| e.1.parent() == file) {
            let mut modes = Vec::new();
            for (id, n, d, desc) in self.options(entity) {
                modes.push(AcpModeOption {
                    id: id.0.clone(),
                    name: n.as_str().into(),
                    description: desc.then(|| d.0.clone()),
                });
            }
            rows.push(AgentModes {
                agent_key: a.0.clone(),
                url: u.0.clone(),
                selected: s.0.clone(),
                modes,
            });
        }
        rows
    }

    fn selected(&self, kind: Kind, agent: &str) -> Option<&str> {
        let f = self.ready(kind).then(|| self.file(kind)).flatten()?;
        self.entries
            .iter()
            .find_map(|e| (e.1.parent() == f && e.2.0 == agent).then_some(e.3.0.as_str()))
    }

    fn options(&self, entity: Entity) -> Vec<(&OptionId, &Name, &Description, bool)> {
        let mut out: Vec<_> = self
            .options
            .iter()
            .filter(|o| o.1.parent() == entity)
            .collect();
        out.sort_unstable_by_key(|o| o.5.0);
        out.into_iter().map(|o| (o.2, o.3, o.4, o.6)).collect()
    }
}
