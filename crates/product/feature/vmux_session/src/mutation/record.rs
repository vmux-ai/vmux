use bevy_ecs::prelude::*;
pub use vmux_contract::session::mutation::{Creation, Mutation, MutationKind};
use vmux_ecs::{CreatedAt, Cwd, Description, LastActivatedAt};

use crate::{Session, SessionId, Stage, StageChangedAt};

pub(super) struct CreationBundle<'a>(pub(super) &'a Creation);

impl CreationBundle<'_> {
    pub(super) fn build(self, id: SessionId) -> impl Bundle {
        (
            Session,
            id,
            Name::new(self.0.name.clone()),
            Description(self.0.description.clone()),
            Cwd(self.0.cwd.clone()),
            CreatedAt(self.0.created_at),
            LastActivatedAt(self.0.activated_at),
            Stage(self.0.stage.clone()),
            StageChangedAt(self.0.activated_at),
        )
    }
}
