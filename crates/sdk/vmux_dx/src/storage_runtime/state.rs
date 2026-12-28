use std::fs::{File, Metadata as FsMetadata};
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationPolicy, OperationTarget};

use super::Purpose;
use super::jobs::DEFAULT_DIRECTORY_BATCH;
use crate::execution::Failure;
use crate::target_lock::TargetLock;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Prepare,
    Discover,
    Measure,
    Cleanup,
    Apply,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum DecideSet {
    Core,
    Report,
    Wake,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum ReleaseSet {
    Release,
    Finish,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Stage {
    Collect,
    Decide,
    Admit,
    Submit,
    Release,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestKind {
    Validate,
    Check,
    Guard,
    Preflight,
    Finish,
    Report,
    Clean,
}

#[derive(Component)]
#[require(Phase, ScanBatch)]
pub(crate) struct Captured {
    pub root: Entity,
    pub attempt: u64,
}

#[derive(Component, Clone, Copy)]
pub(super) struct ScanBatch(pub(super) usize);

impl Default for ScanBatch {
    fn default() -> Self {
        Self(DEFAULT_DIRECTORY_BATCH)
    }
}

#[derive(Component, Default)]
pub(super) struct DepsBuffer(pub(super) Vec<(PathBuf, FsMetadata)>);

#[derive(Component)]
pub(crate) struct Loan(pub Option<Arc<TargetLock>>);

#[derive(Component, Clone, Copy)]
pub(super) struct Root(pub(super) Entity);

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Target,
    Canonical,
    Capacity,
    Tag,
    TagRead,
    Roots,
    Profiles,
    Caches,
    Processes,
    Usage,
    Protection,
    Locks,
    Select,
    Removing,
    FinalCapacity,
    Reporting,
}

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Sent;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct SubmittedParent(pub(super) Entity);

#[derive(Component)]
pub(super) struct Received;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PurposeKind {
    Target,
    Canonical,
    Capacity,
    Tag,
    Roots,
    Profiles,
    Caches,
    CacheEntries,
    Increments,
    Usage,
    Revision,
    Lock,
    Delete,
    Seed,
}

#[derive(Component)]
pub(super) struct Metadata(pub(super) FsMetadata);

#[derive(Component)]
pub(super) struct Profile;

#[derive(Component)]
pub(super) struct Cache;

#[derive(Component)]
pub(super) struct Incremental;

#[derive(Component)]
pub(super) struct Deps;

#[derive(Component)]
pub(super) struct DepFile;

#[derive(Component)]
pub(super) struct Increment;

#[derive(Component)]
pub(super) struct IncrementalUsage(pub(super) u64);

#[derive(Component)]
pub(super) struct DepsUsage(pub(super) u64);

#[derive(Component)]
pub(super) struct Checked;

#[derive(Component)]
pub(super) struct Artifact;

#[derive(Component)]
pub(super) struct Expanded;

#[derive(Component)]
pub(super) struct Protected;

#[derive(Component)]
pub(super) struct Removed;

#[derive(Component)]
pub(super) struct Lock(pub(super) Arc<File>);

#[derive(Component)]
pub(super) struct Opening;

#[derive(Component)]
pub(super) struct Observation(pub(super) Entity);

#[derive(Component)]
pub(super) struct Capacity(pub(super) u64);

#[derive(Component)]
pub(super) struct Usage(pub(super) u64);

#[derive(Component)]
pub(super) struct Current(pub(super) String);

#[derive(Component)]
pub(super) struct Pruning;

#[derive(Component)]
pub(super) struct Seed;

#[derive(Component)]
pub(super) struct Tagged;

#[derive(Component)]
pub(super) struct Choosing;

#[derive(Component)]
pub(super) struct Queued;

#[derive(Component)]
pub(super) struct SeedChecked;

#[derive(Component)]
pub(super) struct Processed;

#[derive(Component)]
pub(super) struct Search;

#[derive(Component)]
pub(super) struct Candidate;

#[derive(Component)]
pub(super) struct Missing;

#[derive(Component)]
pub(super) struct Anchor(pub(super) PathBuf);

pub(super) struct StorageIoJob<J: Component> {
    pub(super) job: J,
    pub(super) root: Entity,
    pub(super) purpose: Purpose,
}

impl<J: Component> Command for StorageIoJob<J> {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.spawn((
            OperationBundle::named("dx.storage.io"),
            OperationTarget::new(self.root),
            OperationPolicy::SerializePerTarget,
            self.job,
            self.purpose,
            Root(self.root),
            ChildOf(self.root),
        ));
    }
}
