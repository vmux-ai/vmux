use bevy_ecs::prelude::*;
pub use vmux_contract::session::mutation::{Creation, Mutation, MutationKind};
use vmux_ecs::{CreatedAt, Cwd, Description, LastActivatedAt};

use crate::{Session, SessionId, Stage, StageChangedAt};

#[derive(Bundle)]
pub(super) struct CreationBundle {
    session: Session,
    id: SessionId,
    name: Name,
    description: Description,
    cwd: Cwd,
    created_at: CreatedAt,
    last_activated_at: LastActivatedAt,
    stage: Stage,
    stage_changed_at: StageChangedAt,
}

impl From<(SessionId, &Creation)> for CreationBundle {
    fn from((id, creation): (SessionId, &Creation)) -> Self {
        Self {
            session: Session,
            id,
            name: Name::new(creation.name.clone()),
            description: Description(creation.description.clone()),
            cwd: Cwd(creation.cwd.clone()),
            created_at: CreatedAt(creation.created_at),
            last_activated_at: LastActivatedAt(creation.activated_at),
            stage: Stage(creation.stage.clone()),
            stage_changed_at: StageChangedAt(creation.activated_at),
        }
    }
}
