use crate::state::CheckedOutBranch;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use std::fs::Metadata;
use std::path::PathBuf;
use vmux_ecs::{Cwd, OperationTarget};

use crate::platform::FileIdentity;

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
        let (device, inode) = FileIdentity::from(metadata).0.unwrap_or((0, 0));
        Self { device, inode }
    }
}

pub(super) struct IdentityOps(pub(super) Identity);

impl IdentityOps {
    pub(super) fn matches(self, metadata: &Metadata) -> bool {
        metadata.is_dir() && FileIdentity::from(metadata).0 == Some((self.0.device, self.0.inode))
    }
}

#[derive(QueryData)]
pub(super) struct LeaseRow {
    pub(super) entity: Entity,
    pub(super) cwd: &'static Cwd,
    pub(super) branch: &'static CheckedOutBranch,
    pub(super) lease: &'static Lease,
    pub(super) owner: Option<&'static OperationTarget>,
}

#[derive(Clone, Copy)]
pub(super) struct LeaseLookup(pub(super) Option<(Entity, Phase, Option<Entity>)>);

impl From<(&Query<'_, '_, LeaseRow, With<Checkout>>, &std::path::Path)> for LeaseLookup {
    fn from((leases, path): (&Query<'_, '_, LeaseRow, With<Checkout>>, &std::path::Path)) -> Self {
        for row in leases {
            if row.cwd.0 == path {
                return Self(Some((
                    row.entity,
                    row.lease.0,
                    row.owner.map(OperationTarget::entity),
                )));
            }
        }
        Self(None)
    }
}
