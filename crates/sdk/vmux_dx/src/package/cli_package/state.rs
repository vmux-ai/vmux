use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;

use crate::execution::Failure;

#[derive(EntityEvent)]
pub(crate) struct Requested<T: Component> {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
    pub input: T,
}

#[derive(Component, Clone)]
pub(crate) struct Compile;

#[derive(Component, Clone)]
pub(crate) struct Package {
    pub preview: bool,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct Scope {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Start,
    Compiling,
    Version,
    Probe,
    Directory,
    Temporary,
    SignBinary,
    Archive,
    SignArchive,
    Verify,
    Publication,
    Done,
}

#[derive(Component)]
pub(super) struct Version(pub(super) String);

#[derive(Component)]
pub(super) struct Published(pub(super) Entity);

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Io {
    pub(super) purpose: Purpose,
}

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct AcceptedIo {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[derive(Component)]
pub(crate) struct Witness {
    pub(super) owner: Entity,
    pub(crate) context: Entity,
}

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Clone, Copy, Default)]
pub(super) enum Purpose {
    #[default]
    Compile,
    Version,
    Probe,
    Directory,
    Temporary,
    Binary,
    Archive,
    Signature,
    ArchiveBytes,
    SignatureBytes,
}

#[derive(Bundle)]
pub(super) struct IoBundle<J: Component> {
    io: Io,
    owner: Owner,
    job: J,
    operation: OperationBundle,
    parent: ChildOf,
}

impl<J: Component> From<(Entity, Purpose, J)> for IoBundle<J> {
    fn from((root, purpose, job): (Entity, Purpose, J)) -> Self {
        Self {
            io: Io { purpose },
            owner: Owner(root),
            job,
            operation: OperationBundle::named("dx.cli-package.io"),
            parent: ChildOf(root),
        }
    }
}
