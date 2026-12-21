use std::collections::HashMap;
#[cfg(feature = "app")]
use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::prelude::*;
use vmux_api::open_target::{OpenTarget, PaneOpenMode};
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description};

use crate::{
    AgentId, ArchiveState, ProviderKind, ProviderSession, ProviderSessionId, SourceUpdatedAt,
};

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

#[cfg(feature = "app")]
#[derive(Component, Clone, PartialEq, Eq)]
pub struct NativeContext(Option<(Entity, String, PathBuf)>);

#[cfg(feature = "app")]
impl NativeContext {
    pub fn capture(
        entity: Option<Entity>,
        profile: Option<&vmux_ecs::profile::Profile>,
        paths: Option<&vmux_ecs::profile::ProfilePaths>,
    ) -> Self {
        let context = match (entity, profile, paths) {
            (Some(entity), Some(profile), Some(paths)) => {
                Some((entity, profile.id().to_string(), paths.profile()))
            }
            _ => None,
        };
        Self(context)
    }
}

#[cfg(feature = "app")]
#[derive(Clone, Copy)]
pub struct NativeContextOps<'a>(pub &'a NativeContext);

#[cfg(feature = "app")]
impl NativeContextOps<'_> {
    pub fn matches(
        self,
        entity: Option<Entity>,
        profile: Option<&vmux_ecs::profile::Profile>,
        paths: Option<&vmux_ecs::profile::ProfilePaths>,
    ) -> bool {
        *self.0 == NativeContext::capture(entity, profile, paths)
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

impl DestinationOps {
    pub fn opens_in_place(self) -> bool {
        matches!(
            self.0.open,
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
    pub(super) generation: u64,
}

#[derive(Component)]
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

impl Record<'_> {
    pub fn snapshot(&self) -> ProviderSession {
        ProviderSession {
            kind: self.kind.0.clone(),
            sid: self.id.0.clone(),
            agent: self.agent.0.clone(),
            agent_name: self
                .agent_name
                .map_or_else(String::new, |name| name.as_str().to_string()),
            name: self.name.as_str().to_string(),
            description: self.description.0.clone(),
            cwd: self.cwd.0.to_string_lossy().into_owned(),
            created_at: self.created_at.0,
            updated_at: self.updated_at.0,
            conversation_title: self.conversation_title.0.clone(),
            last_prompt: self.last_prompt.0.clone(),
            archive: self.archive_observed_at.map(|at| match self.archived_at {
                Some(_) => ArchiveState::Archived(at.0),
                None => ArchiveState::Active(at.0),
            }),
        }
    }

    pub fn source_updated_at(&self) -> i64 {
        self.updated_at
            .0
            .max(self.archive_observed_at.map_or(0, |at| at.0))
    }
}
