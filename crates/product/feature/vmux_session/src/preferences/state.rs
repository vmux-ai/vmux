use std::path::PathBuf;

use bevy_ecs::prelude::*;
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;

use super::codec::Content;

#[derive(Component)]
pub(crate) struct Root;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Models,
    Modes,
}

#[derive(Clone, Copy)]
pub(crate) struct KindOps(pub(crate) Kind);

impl KindOps {
    pub(crate) const CANONICAL_FILE: &'static str = "session-preferences.ron";

    pub(crate) fn filename(self) -> &'static str {
        Self::CANONICAL_FILE
    }

    pub(crate) fn section_name(self) -> &'static str {
        match self.0 {
            Kind::Models => "Agent models",
            Kind::Modes => "Agent modes",
        }
    }
}

#[derive(Component)]
pub(crate) struct File {
    pub(crate) pending: Option<Entity>,
    pub(crate) retry_allowed: bool,
    pub(super) next_order: u32,
}

#[derive(Component)]
pub(crate) struct FilePath(pub(crate) PathBuf);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct Ready;

#[derive(Component)]
pub(crate) struct Preference;

#[derive(Component, Default)]
pub(crate) struct Selection(pub(crate) String);

#[derive(Component, Default)]
pub(crate) struct SourceUrl(pub(crate) String);

#[derive(Component)]
pub(super) struct Choice;

#[derive(Component)]
pub(super) struct OptionId(pub(super) String);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct Described;

#[derive(Component)]
pub(crate) struct Queued {
    pub(super) consumed: bool,
}

#[derive(Message)]
pub struct ProfileRequested(pub PathBuf);

#[derive(Message)]
pub struct RetryPreferences {
    pub kind: Kind,
}

#[derive(Event)]
pub(crate) struct Loaded {
    pub(crate) file: Entity,
    pub(crate) content: Content,
}

#[derive(EntityEvent)]
pub(crate) struct Drain {
    #[event_target]
    pub(crate) file: Entity,
}

#[derive(EntityEvent)]
pub(super) struct Apply<T: Component> {
    #[event_target]
    pub(super) file: Entity,
    pub(super) request: T,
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
