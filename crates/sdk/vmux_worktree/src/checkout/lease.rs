use bevy_ecs::prelude::*;
use std::fs::Metadata;
use std::path::PathBuf;
use vmux_ecs::{Cwd, OperationTarget};
use vmux_git::state::CheckedOutBranch;

use crate::platform::{Host, WorktreePlatform};

#[derive(Component)]
pub(super) struct Checkout;

#[derive(Component)]
pub(super) struct Repository;

#[derive(Component)]
pub(super) struct CommonDirectory(pub PathBuf);

#[derive(Component)]
pub(super) struct InitialRevision(pub String);

#[derive(Component)]
pub(super) struct DeleteBranch;

#[derive(Component)]
pub(super) struct DirectoryGuard {
    pub(super) _directory: std::sync::Arc<std::fs::File>,
}

#[derive(Component)]
pub(super) struct Durable;

#[derive(Component)]
pub(super) struct JournalPath(pub PathBuf);

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lease(pub Phase);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Reserved,
    Prepared,
    Cleaning,
    Committed,
    Retained,
    Released,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Identity {
    device: u64,
    inode: u64,
}

impl Identity {
    pub(super) fn from_metadata(metadata: &Metadata) -> Self {
        let (device, inode) = Host::metadata_identity(metadata).unwrap_or((0, 0));
        Self { device, inode }
    }
}

pub(super) struct IdentityOps(pub(super) Identity);

impl IdentityOps {
    pub(super) fn matches(self, metadata: &Metadata) -> bool {
        metadata.is_dir()
            && Host::metadata_identity(metadata) == Some((self.0.device, self.0.inode))
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Leases<'w, 's> {
    pub(super) checkouts: Query<
        'w,
        's,
        (
            Entity,
            &'static Cwd,
            &'static CheckedOutBranch,
            &'static Lease,
        ),
        With<Checkout>,
    >,
    owners: Query<'w, 's, &'static OperationTarget, With<Checkout>>,
}

impl Leases<'_, '_> {
    pub(super) fn find(&self, path: &std::path::Path) -> Option<(Entity, Phase, Option<Entity>)> {
        for (entity, cwd, _, lease) in &self.checkouts {
            if cwd.0 == path {
                let owner = self.owners.get(entity).ok().map(OperationTarget::entity);
                return Some((entity, lease.0, owner));
            }
        }
        None
    }

    pub(super) fn owns(&self, checkout: Entity, operation: Entity) -> bool {
        self.owners
            .get(checkout)
            .is_ok_and(|owner| owner.entity() == operation)
    }
}
