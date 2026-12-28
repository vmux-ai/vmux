use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;

use super::Purpose;
use crate::execution::Failure;

#[derive(EntityEvent)]
pub(crate) struct Requested {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct PendingReset {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Select,
    Inspect,
    Canonical,
    Observe,
    Timestamp,
    Stores,
    Sessions,
    Logs,
    Done,
}

#[derive(Component)]
pub(super) struct Development;

#[derive(Component)]
pub(super) struct Suffix(pub(super) String);

#[derive(Component)]
pub(super) struct Observation(pub(super) Entity);

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Io;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Enumerated;

#[derive(Component)]
pub(super) struct Store;

#[derive(Component)]
pub(super) struct Session;

#[derive(Component)]
pub(super) struct Candidate;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PurposeKind {
    Root,
    Store,
    Profiles,
    Session,
    Logs,
}

#[derive(Bundle)]
pub(super) struct IoBundle<J: Component> {
    io: Io,
    owner: Owner,
    purpose: Purpose,
    job: J,
    operation: OperationBundle,
    parent: ChildOf,
}

impl<J: Component> From<(Entity, Purpose, J)> for IoBundle<J> {
    fn from((owner, purpose, job): (Entity, Purpose, J)) -> Self {
        Self {
            io: Io,
            owner: Owner(owner),
            purpose,
            job,
            operation: OperationBundle::named("dx.reset.io"),
            parent: ChildOf(owner),
        }
    }
}
