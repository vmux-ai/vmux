use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_ecs::{CreatedAt, Cwd, Description, LastActivatedAt};

use crate::{AgentId, Session, SessionId, Stage, StageChangedAt, StageId};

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
    pub cwd: Option<std::path::PathBuf>,
    pub agent: Option<AgentId>,
    pub stage: Option<StageId>,
    pub archived_at: Option<i64>,
}

impl Mutation {
    fn empty(kind: MutationKind) -> Self {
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

    pub fn create(creation: Creation) -> Self {
        Self {
            creation: Some(creation),
            ..Self::empty(MutationKind::Create)
        }
    }

    pub fn rename(name: String) -> Self {
        Self {
            name: Some(name),
            ..Self::empty(MutationKind::Rename)
        }
    }

    pub fn describe(description: String) -> Self {
        Self {
            description: Some(description),
            ..Self::empty(MutationKind::Describe)
        }
    }

    pub fn summarize(title: String, description: String) -> Self {
        Self {
            name: Some(title),
            description: Some(description),
            ..Self::empty(MutationKind::Summarize)
        }
    }

    pub fn change_workspace(cwd: std::path::PathBuf) -> Self {
        Self {
            cwd: Some(cwd),
            ..Self::empty(MutationKind::ChangeWorkspace)
        }
    }

    pub fn bind_agent(agent: AgentId, cwd: std::path::PathBuf) -> Self {
        Self {
            agent: Some(agent),
            cwd: Some(cwd),
            ..Self::empty(MutationKind::BindAgent)
        }
    }

    pub fn change_stage(stage: StageId) -> Self {
        Self {
            stage: Some(stage),
            ..Self::empty(MutationKind::ChangeStage)
        }
    }

    pub fn archive(archived_at: Option<i64>) -> Self {
        Self {
            archived_at,
            ..Self::empty(MutationKind::Archive)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Reflect)]
#[type_path = "vmux_session"]
pub struct Creation {
    pub name: String,
    pub description: String,
    pub cwd: std::path::PathBuf,
    pub agent: Option<AgentId>,
    pub stage: StageId,
    pub created_at: i64,
    pub activated_at: i64,
    pub local: bool,
}

impl Creation {
    pub(super) fn bundle(&self, id: SessionId) -> impl Bundle {
        (
            Session,
            id,
            Name::new(self.name.clone()),
            Description(self.description.clone()),
            Cwd(self.cwd.clone()),
            CreatedAt(self.created_at),
            LastActivatedAt(self.activated_at),
            Stage(self.stage.clone()),
            StageChangedAt(self.activated_at),
        )
    }
}
