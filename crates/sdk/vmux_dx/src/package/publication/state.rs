use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;

use super::Purpose;
use crate::execution::Failure;
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

#[derive(Component)]
pub(crate) struct Publication {
    pub owner: Entity,
    pub lease: Option<Arc<TargetLock>>,
    pub context: Entity,
    pub attempt: u64,
    pub staging: Arc<Temporary>,
}

#[derive(Component)]
#[require(State)]
pub(crate) struct Move;

#[derive(Component)]
pub(crate) struct Destination(pub PathBuf);

#[derive(Component, Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum State {
    #[default]
    Pending,
    Inspecting,
    Prepared,
    BackingUp,
    BackupFailed,
    BackedUp,
    Publishing,
    Published,
    RollbackInspect,
    Removing,
    Restoring,
    RestoreFailed,
    Restored,
}

#[derive(Component)]
pub(super) struct Backup(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Aborting;

#[derive(Component)]
pub(crate) struct Failed(pub Failure);

#[derive(Component)]
pub(crate) struct Drained;

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Io;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct Reported;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PurposeKind {
    Inspect,
    Backup,
    BackupProbe,
    Publish,
    Remove,
    Restore,
    Rollback,
}

#[derive(Bundle)]
pub(super) struct IoRequest<J: Component> {
    io: Io,
    owner: Owner,
    purpose: Purpose,
    job: J,
    operation: OperationBundle,
    parent: ChildOf,
}

impl<J: Component> From<(Entity, Purpose, J)> for IoRequest<J> {
    fn from((root, purpose, job): (Entity, Purpose, J)) -> Self {
        Self {
            io: Io,
            owner: Owner(root),
            purpose,
            job,
            operation: OperationBundle::named("dx.publication.io"),
            parent: ChildOf(root),
        }
    }
}
