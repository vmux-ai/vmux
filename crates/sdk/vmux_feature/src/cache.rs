use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use vmux_ecs::Revision;
use vmux_job::{JobPlugin, JobSet};

use crate::cache_document::{Envelope, OffRecord, SavedSnapshot};
use crate::driver::cache::{Cleanup, Confirm, Open, Write, Writer};
use crate::flag::{Assignment, Configuration, Context};
use crate::manifest::FeatureManifest;
use crate::runtime::Lease;
use crate::{Generation, Provider, Set};

mod allocations;
mod journal;
#[cfg(feature = "http")]
mod reclaim;
#[cfg(feature = "http")]
mod reclaim_commit;
mod retention;
mod snapshots;
mod store;
#[cfg(test)]
mod tests;

pub struct CachePlugin;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bind;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StagePhase {
    Observe,
    Detect,
    ReceiveSnapshot,
    ReceiveAssignments,
    Disable,
    ClearPropose,
    ClearCommit,
    ClearPrepare,
    PrepareAssignments,
    PrepareSnapshot,
    Send,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ApplyPhase {
    Io,
    Disable,
    Assignments,
    Snapshot,
}

impl bevy_app::Plugin for CachePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::FeaturePlugin>() {
            app.add_plugins(crate::FeaturePlugin);
        }
        app.add_plugins((
            crate::experiment::ExperimentPlugin,
            JobPlugin::<Open>::default(),
            JobPlugin::<Write>::default(),
            JobPlugin::<Confirm>::default(),
            JobPlugin::<Cleanup>::default(),
        ))
        .add_message::<SaveSnapshot>()
        .add_message::<SaveAssignment>()
        .add_message::<RetireAssignments>()
        .init_resource::<CacheLimits>()
        .add_message::<Accepted>()
        .add_message::<RetentionAccepted>()
        .add_message::<RetentionCleared>()
        .configure_sets(
            Update,
            (
                StagePhase::Observe,
                StagePhase::Detect,
                StagePhase::ReceiveSnapshot,
                StagePhase::ReceiveAssignments,
                StagePhase::Disable,
                StagePhase::ClearPropose,
                StagePhase::ClearCommit,
                StagePhase::ClearPrepare,
                StagePhase::PrepareAssignments,
                StagePhase::PrepareSnapshot,
                StagePhase::Send,
            )
                .chain()
                .after(Set::Accept)
                .before(Set::Evaluate),
        )
        .configure_sets(
            Update,
            (
                ApplyPhase::Io,
                ApplyPhase::Disable,
                ApplyPhase::Assignments,
                ApplyPhase::Snapshot,
            )
                .chain()
                .after(JobSet::Apply)
                .before(Set::Accept),
        )
        .add_plugins((
            store::StorePlugin,
            retention::RetentionPlugin,
            snapshots::SnapshotsPlugin,
            allocations::AllocationsPlugin,
            journal::JournalPlugin,
        ));
        #[cfg(feature = "http")]
        app.add_plugins((reclaim::ReclaimPlugin, reclaim_commit::ReclaimCommitPlugin));
    }
}

#[derive(Component)]
#[require(Revision)]
pub struct Store;

#[derive(Component, Clone)]
#[component(immutable)]
pub struct Location(pub PathBuf);

#[derive(Component, Clone, PartialEq, Eq)]
#[component(immutable)]
pub struct Binding {
    pub store: Entity,
    pub identity: String,
    pub installation: String,
}

#[derive(Component)]
pub struct StoreFailure(pub String);

#[derive(Component)]
struct Opening;

#[derive(Component)]
struct Ready;

#[derive(Component)]
struct Handle(Arc<Writer>);

#[derive(Component)]
struct LastOperation(Option<Uuid>);

#[derive(Component)]
struct Artifact {
    identity: String,
    bytes: Vec<u8>,
}

#[derive(Component)]
struct Retained;

#[derive(Component)]
struct Environment(String);

#[derive(Component)]
struct Installation(String);

#[derive(Component)]
struct DurableRevision(u64);

#[derive(Component)]
struct Restored {
    generation: u64,
}

#[derive(Message)]
pub struct SaveSnapshot {
    pub store: Entity,
    pub identity: String,
    pub document: crate::snapshot::Document,
}

#[derive(Message)]
pub struct SaveAssignment {
    pub store: Entity,
    pub assignment: Assignment,
}

#[derive(Resource)]
pub struct CacheLimits {
    pub assignment_count: usize,
    pub assignment_bytes: usize,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self {
            assignment_count: 4096,
            assignment_bytes: 2 * 1024 * 1024,
        }
    }
}

#[derive(Component)]
pub struct AssignmentCapacity;

#[derive(Message, Clone, Component)]
#[component(immutable)]
pub struct RetireAssignments {
    pub store: Entity,
    pub environment: String,
    pub flag: String,
    pub generation: String,
}

#[derive(Component)]
struct Assign(Assignment);

#[derive(Message)]
pub struct Accepted {
    pub store: Entity,
    pub operation: Uuid,
    pub sequence: u64,
}

#[derive(Component)]
struct Save {
    identity: String,
    document: crate::snapshot::Document,
}

#[derive(Component)]
struct Disable {
    evaluation: Entity,
    record: OffRecord,
}

#[derive(Message)]
pub struct RetentionAccepted {
    pub evaluation: Entity,
    pub operation: Uuid,
    pub revision: u64,
}

#[derive(Message)]
pub struct RetentionCleared {
    pub evaluation: Entity,
    pub operation: Uuid,
    pub revision: u64,
}

#[derive(Component)]
struct Abandoned;

#[derive(Component)]
struct Writing(Entity);

#[derive(Component)]
#[require(Phase = Phase::Write)]
struct Plan {
    operation: Uuid,
    sequence: u64,
    bytes: Arc<[u8]>,
    fingerprint: [u8; 32],
    envelope: Envelope,
}

impl Plan {
    fn capture(mut envelope: Envelope) -> Result<Self, String> {
        envelope.sequence = envelope
            .sequence
            .checked_add(1)
            .ok_or("cache sequence is exhausted")?;
        let operation = Uuid::new_v4();
        envelope.operation = Some(operation);
        if let Some(journal) = &mut envelope.clear
            && journal.operation.is_nil()
        {
            journal.operation = operation;
        }
        let bytes = envelope.encode()?;
        Ok(Self {
            operation,
            sequence: envelope.sequence,
            fingerprint: Sha256::digest(&bytes).into(),
            bytes: Arc::from(bytes),
            envelope,
        })
    }

    fn correlated(&self) -> bool {
        self.envelope.sequence == self.sequence && self.envelope.operation == Some(self.operation)
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Write,
    Confirm,
    Cleanup,
    Accepted,
}

#[derive(Component)]
struct Waiting;

#[derive(Component)]
struct RetryAt(u64);

#[derive(Component)]
pub struct WriteFailure(pub String);

type WritableStores<'w, 's> =
    Query<'w, 's, (), (With<Ready>, Without<Writing>, Without<StoreFailure>)>;

#[derive(SystemParam)]
struct RetentionData<'w, 's> {
    providers: Query<
        'w,
        's,
        (
            &'static Name,
            &'static Revision,
            &'static Generation,
            &'static Lease,
            &'static Binding,
        ),
        With<Provider>,
    >,
    sources: Query<'w, 's, &'static FeatureManifest>,
    contexts: Query<'w, 's, &'static Context>,
    configurations: Query<'w, 's, (&'static Name, &'static ChildOf, &'static Configuration)>,
}

#[derive(SystemParam)]
struct Stored<'w, 's> {
    headers: Query<'w, 's, (&'static Revision, &'static LastOperation), With<Store>>,
    artifacts: Query<'w, 's, (&'static ChildOf, &'static Artifact)>,
    assignments: Query<'w, 's, (&'static ChildOf, &'static Assignment)>,
    retained: Query<
        'w,
        's,
        (
            &'static Name,
            &'static Environment,
            &'static Installation,
            &'static DurableRevision,
            &'static ChildOf,
        ),
        With<Retained>,
    >,
}

impl Stored<'_, '_> {
    fn envelope(&self, store: Entity) -> Result<Envelope, String> {
        let mut envelope = Envelope::empty();
        let (sequence, operation) = self
            .headers
            .get(store)
            .map_err(|_| "cache Store is missing")?;
        envelope.sequence = sequence.0;
        envelope.operation = operation.0;
        for (owner, assignment) in &self.assignments {
            if owner.parent() == store {
                envelope.assignments.push(assignment.clone());
            }
        }
        for (owner, artifact) in &self.artifacts {
            if owner.parent() == store {
                envelope.snapshots.push(SavedSnapshot {
                    identity: artifact.identity.clone(),
                    document: crate::snapshot::Document::decode(&artifact.bytes)?,
                });
            }
        }
        for (flag, environment, installation, revision, owner) in &self.retained {
            if owner.parent() == store && revision.0 > 0 {
                envelope.retained.push(OffRecord {
                    environment: environment.0.clone(),
                    installation: installation.0.clone(),
                    flag: flag.as_str().into(),
                    revision: revision.0,
                });
            }
        }
        Ok(envelope)
    }
}
