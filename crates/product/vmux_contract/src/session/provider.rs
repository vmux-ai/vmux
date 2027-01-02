use std::collections::HashMap;
#[cfg(feature = "headless-host")]
use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::prelude::*;
use vmux_api::open_target::{OpenTarget, PaneOpenMode};

use super::model::{AgentId, ProviderKind, ProviderSessionId, SourceUpdatedAt};
pub use super::provider_entries::Entries;
use super::summary::{ArchiveState, ProviderSession};
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description};
#[cfg(feature = "headless-host")]
use vmux_profile::{Paths, Profile, StateDirectory};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Prepared;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ready;

#[derive(Component)]
pub struct Source;

#[derive(Component, Default)]
pub struct Discovery {
    pub complete: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Acp,
    Native,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Capability {
    #[default]
    Unprobed,
    Pending,
    Supported,
    Unsupported,
    Failed,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Generation(pub u64);

#[derive(Component)]
pub struct Entry;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ConversationTitle(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct LastPrompt(pub String);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveObservedAt(pub i64);

#[derive(Component, Clone, Copy, Debug)]
pub struct Read {
    pub generation: u64,
    pub wire_id: u64,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct Started(pub Instant);

#[derive(Component, Clone, Copy, Debug)]
pub struct ArchiveWrittenAt(pub Instant);

#[derive(Component, Clone, Copy, Debug)]
pub struct ArchiveRead {
    pub generation: u64,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct ArchiveWrite {
    pub revision: u64,
    pub archived: bool,
}

#[cfg(feature = "headless-host")]
#[derive(Component, Clone, PartialEq, Eq)]
pub struct NativeContext(Option<(Entity, String, PathBuf)>);

#[cfg(feature = "headless-host")]
impl From<(Option<Entity>, Option<&Profile>, Option<&Paths>)> for NativeContext {
    fn from((entity, profile, paths): (Option<Entity>, Option<&Profile>, Option<&Paths>)) -> Self {
        let context = match (entity, profile, paths) {
            (Some(entity), Some(profile), Some(paths)) => Some((
                entity,
                profile.id.clone(),
                PathBuf::from(StateDirectory(paths)),
            )),
            _ => None,
        };
        Self(context)
    }
}

#[derive(Message, Event)]
pub struct ArchivesReceived {
    pub operation: Entity,
    pub result: Result<Option<HashMap<String, ArchiveState>>, String>,
}

#[derive(Message, Event)]
pub struct ArchiveWritten {
    pub operation: Entity,
    pub state: ArchiveState,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Destination {
    pub origin: Entity,
    pub stack: Entity,
    pub pane: Option<Entity>,
    pub space: Option<Entity>,
    pub window: Option<Entity>,
    pub open: OpenTarget,
}

#[derive(Clone, Copy)]
pub struct DestinationOps(pub Destination);

impl From<DestinationOps> for bool {
    fn from(destination: DestinationOps) -> Self {
        matches!(
            destination.0.open,
            OpenTarget::InPlace
                | OpenTarget::InPane {
                    mode: PaneOpenMode::InPlace,
                    ..
                }
        )
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub struct Import {
    pub generation: u64,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Opened;

#[derive(Message, Event)]
pub struct ImportRequested {
    pub entry: Entity,
    pub agent: AgentId,
    pub destination: Destination,
}

#[derive(EntityEvent)]
pub struct Opening {
    pub entity: Entity,
}

#[derive(EntityEvent)]
pub struct Imported {
    pub entity: Entity,
    pub operation: Entity,
}

#[derive(Message, Event)]
pub struct Received {
    pub operation: Entity,
    pub supported: bool,
    pub result: Result<Vec<ProviderSession>, String>,
}

pub struct Record<'a> {
    pub entity: Entity,
    pub source: Entity,
    pub kind: &'a ProviderKind,
    pub id: &'a ProviderSessionId,
    pub agent: &'a AgentId,
    pub name: &'a Name,
    pub description: &'a Description,
    pub cwd: &'a Cwd,
    pub created_at: &'a CreatedAt,
    pub updated_at: &'a SourceUpdatedAt,
    pub conversation_title: &'a ConversationTitle,
    pub last_prompt: &'a LastPrompt,
    pub archived_at: Option<&'a ArchivedAt>,
    pub archive_observed_at: Option<&'a ArchiveObservedAt>,
    pub agent_name: Option<&'a Name>,
}

impl From<&Record<'_>> for SourceUpdatedAt {
    fn from(record: &Record<'_>) -> Self {
        Self(
            record
                .updated_at
                .0
                .max(record.archive_observed_at.map_or(0, |at| at.0)),
        )
    }
}
