use super::Artifact;
use super::Cache;
use super::Capacity;
use super::Captured;
use super::Checked;
use super::Choosing;
use super::Complete;
use super::Current;
use super::DepFile;
use super::Deps;
use super::DepsBuffer;
use super::DepsUsage;
use super::Expanded;
use super::Failed;
use super::Increment;
use super::Incremental;
use super::IncrementalUsage;
use super::Lock;
use super::Metadata;
use super::Missing;
use super::Opening;
use super::Phase;
use super::Processed;
use super::Profile;
use super::Protected;
use super::Pruning;
use super::Purpose;
use super::Queued;
use super::Received;
use super::Removed;
use super::Request;
use super::Root;
use super::ScanBatch;
use super::Search;
use super::Seed;
use super::SeedChecked;
use super::Selected;
use super::Sent;
use super::Submitted;
use super::Tagged;
use super::Usage;
use super::io::{Outcome, SubmittedParent};
use crate::Settings;
use crate::repository::Checkout;
use crate::storage::Storage;
use crate::storage_runtime::jobs::CanonicalPath;
use crate::storage_runtime::jobs::DirectoryBatch;
use crate::storage_runtime::jobs::Done;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::Io;
use crate::storage_runtime::jobs::OpenedFile;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Cwd;
use vmux_ecs::OperationAdmitted;
use vmux_ecs::OperationState;
use vmux_job::BlockingTaskFailed;
use vmux_job::BlockingTaskRunning;

pub(super) type MetadataReplies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Purpose,
        &'static PathMetadata,
    ),
>;

pub(super) type CanonicalReplies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Purpose,
        &'static CanonicalPath,
    ),
>;

pub(super) type ByteReplies<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static FileBytes)>;

pub(super) type EntryReplies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Purpose,
        &'static DirectoryBatch,
    ),
>;

pub(super) type FileReplies<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static OpenedFile)>;

pub(super) type OutputReplies<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static ToolOutput)>;

pub(super) type DoneReplies<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static Done)>;

pub(super) type PendingIo<'w, 's> =
    Query<'w, 's, (&'static Root, &'static Purpose), (With<Io>, Without<Received>)>;

pub(super) type SearchRows<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static Cwd), (With<Search>, Without<Expanded>)>;

pub(super) type UnexpandedProfiles<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static Cwd), (With<Profile>, Without<Expanded>)>;

pub(super) type MissingRoots<'w, 's> = Query<'w, 's, (), With<Missing>>;

pub(super) type Paths<'w, 's> = Query<'w, 's, &'static Cwd>;

pub(super) type ProfilesToOpen<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Root, &'static Cwd),
    (With<Profile>, Without<Lock>, Without<Opening>),
>;

pub(super) type ProfilePaths<'w, 's> = Query<'w, 's, &'static Cwd, With<Profile>>;

pub(super) type HeldLocks<'w, 's> = Query<'w, 's, &'static Lock>;

pub(super) type Parents<'w, 's> = Query<'w, 's, &'static ChildOf>;

pub(super) type ProtectedRows<'w, 's> = Query<'w, 's, (), With<Protected>>;

pub(super) type PruningRoots<'w, 's> = Query<'w, 's, (), With<Pruning>>;

pub(super) type TaggedRoots<'w, 's> = Query<'w, 's, (), With<Tagged>>;

pub(super) type IncrementalValues<'w, 's> = Query<'w, 's, &'static IncrementalUsage>;

pub(super) type DepsValues<'w, 's> = Query<'w, 's, &'static DepsUsage>;

pub(super) type Revisions<'w, 's> = Query<'w, 's, &'static Current>;

pub(super) type ChoosingRoots<'w, 's> = Query<'w, 's, (), With<Choosing>>;

pub(super) type SeedChecks<'w, 's> = Query<'w, 's, (), With<SeedChecked>>;

pub(super) type CacheRows<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Root, &'static Cwd, &'static ChildOf),
    (With<Cache>, Without<Expanded>),
>;

pub(super) type AppRows<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Name,
        &'static Metadata,
        &'static ChildOf,
    ),
    With<Artifact>,
>;

pub(super) type IncrementRows<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Cwd,
        &'static Metadata,
        &'static ChildOf,
        &'static Usage,
    ),
    With<Increment>,
>;

pub(super) type SelectedRows<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Cwd,
        &'static Metadata,
        Has<Seed>,
        Has<Artifact>,
        Has<DepFile>,
    ),
    (
        With<Selected>,
        Without<Protected>,
        Without<Removed>,
        Without<Queued>,
    ),
>;

pub(super) type MeasuredRows<'w, 's> =
    Query<'w, 's, (Entity, &'static Root), Or<(With<Cache>, With<Increment>)>>;

pub(super) type QueuedDepFiles<'w, 's> =
    Query<'w, 's, (&'static Root, &'static ChildOf), (With<DepFile>, With<Queued>)>;

pub(super) type MeasurementRows<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Root,
        &'static Cwd,
        Has<Cache>,
        Has<Incremental>,
        Has<Deps>,
        Option<&'static Usage>,
    ),
    Or<(With<Cache>, With<Increment>)>,
>;

pub(super) type CapacityValues<'w, 's> = Query<'w, 's, &'static Capacity>;

pub(super) type MeasuredTags<'w, 's> = Query<'w, 's, (), With<Tagged>>;

pub(super) type ProcessedRoots<'w, 's> = Query<'w, 's, (), With<Processed>>;

pub(super) type RemovedRows<'w, 's> = Query<'w, 's, (), With<Removed>>;

#[derive(SystemParam)]
pub(super) struct Receipts<'w, 's> {
    pub(super) metadata: MetadataReplies<'w, 's>,
    pub(super) canonical: CanonicalReplies<'w, 's>,
    pub(super) bytes: ByteReplies<'w, 's>,
    pub(super) entries: EntryReplies<'w, 's>,
    pub(super) file: FileReplies<'w, 's>,
    pub(super) output: OutputReplies<'w, 's>,
    pub(super) done: DoneReplies<'w, 's>,
    pub(super) pending: PendingIo<'w, 's>,
}

#[derive(SystemParam)]
pub(super) struct Scan<'w, 's> {
    pub(super) searches: SearchRows<'w, 's>,
    pub(super) profiles: UnexpandedProfiles<'w, 's>,
    pub(super) missing: MissingRoots<'w, 's>,
    pub(super) paths: Paths<'w, 's>,
}

#[derive(SystemParam)]
pub(super) struct DirectoryScans<'w, 's> {
    pub(super) batches: Query<'w, 's, &'static ScanBatch>,
    pub(super) deps: Query<'w, 's, &'static mut DepsBuffer>,
}

impl DirectoryScans<'_, '_> {
    pub(super) fn batch(&self, request: Entity) -> usize {
        self.batches
            .get(request)
            .map(|batch| batch.0)
            .unwrap_or(crate::storage_runtime::jobs::DEFAULT_DIRECTORY_BATCH)
    }
}

#[derive(SystemParam)]
pub(super) struct Profiles<'w, 's> {
    pub(super) available: ProfilesToOpen<'w, 's>,
    pub(super) paths: ProfilePaths<'w, 's>,
    pub(super) locks: HeldLocks<'w, 's>,
    pub(super) parents: Parents<'w, 's>,
    pub(super) active: ProtectedRows<'w, 's>,
}

#[derive(SystemParam)]
pub(super) struct Retention<'w, 's> {
    pub(super) pruning: PruningRoots<'w, 's>,
    pub(super) tagged: TaggedRoots<'w, 's>,
    pub(super) incremental: IncrementalValues<'w, 's>,
    pub(super) deps: DepsValues<'w, 's>,
    pub(super) currents: Revisions<'w, 's>,
    pub(super) choosing: ChoosingRoots<'w, 's>,
    pub(super) seed_checked: SeedChecks<'w, 's>,
}

#[derive(SystemParam)]
pub(super) struct Candidates<'w, 's> {
    pub(super) caches: CacheRows<'w, 's>,
    pub(super) artifacts: AppRows<'w, 's>,
    pub(super) increments: IncrementRows<'w, 's>,
    pub(super) selected: SelectedRows<'w, 's>,
    pub(super) measured: MeasuredRows<'w, 's>,
}

impl Candidates<'_, '_> {
    pub(super) fn next(&self, root: Entity) -> Option<Entity> {
        let mut chosen = None;
        for (entity, owner, _, _, seed, _, _) in &self.selected {
            if owner.0 != root {
                continue;
            }
            if seed {
                return Some(entity);
            }
            if chosen.is_none() {
                chosen = Some(entity);
            }
        }
        chosen
    }
}

#[derive(SystemParam)]
pub(super) struct Metering<'w, 's> {
    pub(super) paths: MeasurementRows<'w, 's>,
    pub(super) capacities: CapacityValues<'w, 's>,
    pub(super) tagged: MeasuredTags<'w, 's>,
    pub(super) processed: ProcessedRoots<'w, 's>,
    pub(super) removed: RemovedRows<'w, 's>,
}

pub(super) type InitializeIncoming<'w, 's> =
    Query<'w, 's, (Entity, &'static Captured), (With<Request>, Without<Cwd>)>;

pub(super) type ReceiveResults<'w, 's, J, V> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Outcome<J, V>>,
        Option<&'static BlockingTaskFailed<Outcome<J, V>>>,
        &'static SubmittedParent,
        &'static ChildOf,
        &'static Root,
    ),
    (
        Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
        Without<Received>,
    ),
>;

pub(super) type ReceiveRequests<'w, 's> =
    Query<'w, 's, (&'static Captured, &'static ChildOf, Option<&'static Failed>)>;

pub(super) type StatusOutputs<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static ToolOutput), Without<Checked>>;

pub(super) type ProtectCandidates<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Root, &'static Cwd),
    Or<(With<Profile>, With<Artifact>, With<Cache>, With<Increment>)>,
>;

pub(super) type EvictRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Captured, &'static Phase),
    (With<Request>, Without<Failed>, Without<Complete>),
>;

pub(super) type ReportRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Request, &'static Captured, &'static Phase),
    (Without<Complete>, Without<Failed>),
>;

pub(super) type CancelRequests<'w, 's> =
    Query<'w, 's, (Entity, &'static Captured), (With<Request>, Without<Sent>)>;

pub(super) type PrunePending<'w, 's> =
    Query<'w, 's, (Entity, &'static Root, &'static ChildOf), (With<Io>, Without<Submitted>)>;

pub(super) type AdmitRequests<'w, 's> =
    Query<'w, 's, (&'static Captured, &'static ChildOf, Option<&'static Failed>)>;

pub(super) type IssuePending<'w, 's, J, V> = Query<
    'w,
    's,
    (
        Entity,
        &'static J,
        &'static Root,
        &'static ChildOf,
        &'static OperationState,
    ),
    (
        With<Io>,
        With<OperationAdmitted>,
        Without<Submitted>,
        Without<BlockingTaskRunning<Outcome<J, V>>>,
    ),
>;

pub(super) type WakeRequests<'w, 's> =
    Query<'w, 's, Entity, (With<Request>, Without<Complete>, Without<Failed>)>;

pub(super) type ReleaseRequests<'w, 's> =
    Query<'w, 's, Entity, (With<Request>, Or<(With<Failed>, With<Complete>)>)>;

pub(super) type FinishRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Captured,
        Option<&'static ChildOf>,
        Option<&'static Failed>,
        Option<&'static Complete>,
    ),
    Without<Sent>,
>;

pub(super) type Requests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Captured,
        &'static mut Phase,
    ),
    (Without<Complete>, Without<Failed>),
>;
pub(super) type Facts<'w, 's> = Query<
    'w,
    's,
    (
        &'static Checkout,
        &'static Settings,
        &'static Storage,
        &'static OperationState,
    ),
>;
