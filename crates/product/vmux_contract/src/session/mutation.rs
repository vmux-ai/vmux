use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_api::session::SessionId;

use super::model::{AgentId, StageId};
use vmux_ecs::revision::Revision;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
#[type_path = "vmux_session"]
pub enum MutationKind {
    Create,
    Rename,
    Describe,
    Summarize,
    ChangeWorkspace,
    BindAgent,
    ChangeStage,
    Archive,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct Mutation {
    pub kind: MutationKind,
    pub creation: Option<Creation>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub cwd: Option<PathBuf>,
    pub agent: Option<AgentId>,
    pub stage: Option<StageId>,
    pub archived_at: Option<i64>,
}

impl From<MutationKind> for Mutation {
    fn from(kind: MutationKind) -> Self {
        Self {
            kind,
            creation: None,
            name: None,
            description: None,
            cwd: None,
            agent: None,
            stage: None,
            archived_at: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Reflect)]
#[type_path = "vmux_session"]
pub struct Creation {
    pub name: String,
    pub description: String,
    pub cwd: PathBuf,
    pub agent: Option<AgentId>,
    pub stage: StageId,
    pub created_at: i64,
    pub activated_at: i64,
    pub local: bool,
}

#[derive(Message, Event, Clone, Debug)]
pub struct Request {
    pub operation: String,
    pub session: SessionId,
    pub expected: Option<Revision>,
    pub mutation: Mutation,
    pub lease: Option<Entity>,
}

impl From<(SessionId, Mutation)> for Request {
    fn from((session, mutation): (SessionId, Mutation)) -> Self {
        Self {
            operation: uuid::Uuid::new_v4().to_string(),
            session,
            expected: None,
            mutation,
            lease: None,
        }
    }
}

impl Command for Request {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

#[derive(Message, Clone, Debug)]
pub struct Committed {
    pub operation: String,
    pub session: SessionId,
    pub revision: Revision,
}

#[derive(Message, Clone, Debug)]
pub struct Rejected {
    pub operation: String,
    pub session: SessionId,
    pub reason: Rejection,
    pub expected: Option<Revision>,
    pub actual: Option<Revision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    Canceled,
    InvalidOperation,
    OperationConflict,
    MissingSession,
    DuplicateSession,
    SessionExists,
    MissingStage,
    Stale,
    RevisionExhausted,
}
