use super::Artifact;
use super::Cache;
use super::Capacity;
use super::Captured;
use super::Choosing;
use super::Complete;
use super::Current;
use super::DepFile;
use super::Deps;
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
use super::Root;
use super::Search;
use super::Seed;
use super::SeedChecked;
use super::Spec;
use super::StorageRuntimePlugin;
use super::Tagged;
use super::Usage;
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
use vmux_ecs::OperationState;
use vmux_ecs::Selected;

pub(super) type RequestRow = (Entity, &'static Spec, &'static Captured, &'static mut Phase);

pub(super) type ActiveRequest = (Without<Complete>, Without<Failed>);

pub(super) type FactRow = (
    &'static Checkout,
    &'static Settings,
    &'static Storage,
    &'static OperationState,
);

#[derive(SystemParam)]
pub(super) struct Receipts<'w, 's> {
    pub(super) metadata: Query<
        'w,
        's,
        (
            Entity,
            &'static Root,
            &'static Purpose,
            &'static PathMetadata,
        ),
    >,
    pub(super) canonical: Query<
        'w,
        's,
        (
            Entity,
            &'static Root,
            &'static Purpose,
            &'static CanonicalPath,
        ),
    >,
    pub(super) bytes: Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static FileBytes)>,
    pub(super) entries: Query<
        'w,
        's,
        (
            Entity,
            &'static Root,
            &'static Purpose,
            &'static DirectoryBatch,
        ),
    >,
    pub(super) file: Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static OpenedFile)>,
    pub(super) output:
        Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static ToolOutput)>,
    pub(super) done: Query<'w, 's, (Entity, &'static Root, &'static Purpose, &'static Done)>,
    pub(super) pending:
        Query<'w, 's, (&'static Root, &'static Purpose), (With<Io>, Without<Received>)>,
}

#[derive(SystemParam)]
pub(super) struct Scan<'w, 's> {
    pub(super) searches:
        Query<'w, 's, (Entity, &'static Root, &'static Cwd), (With<Search>, Without<Expanded>)>,
    pub(super) profiles:
        Query<'w, 's, (Entity, &'static Root, &'static Cwd), (With<Profile>, Without<Expanded>)>,
    pub(super) missing: Query<'w, 's, (), With<Missing>>,
    pub(super) paths: Query<'w, 's, &'static Cwd>,
}

#[derive(SystemParam)]
pub(super) struct Profiles<'w, 's> {
    pub(super) available: Query<
        'w,
        's,
        (Entity, &'static Root, &'static Cwd),
        (With<Profile>, Without<Lock>, Without<Opening>),
    >,
    pub(super) paths: Query<'w, 's, &'static Cwd, With<Profile>>,
    pub(super) locks: Query<'w, 's, &'static Lock>,
    pub(super) parents: Query<'w, 's, &'static ChildOf>,
    pub(super) active: Query<'w, 's, (), With<Protected>>,
}

impl Profiles<'_, '_> {
    pub(super) fn lock_ancestor(
        &self,
        mut entity: Entity,
        stop: Entity,
    ) -> Option<(Entity, std::sync::Arc<std::fs::File>)> {
        while let Ok(parent) = self.parents.get(entity) {
            entity = parent.parent();
            if let Ok(value) = self.locks.get(entity) {
                return Some((entity, value.0.clone()));
            }
            if entity == stop {
                break;
            }
        }
        None
    }
}

#[derive(SystemParam)]
pub(super) struct Retention<'w, 's> {
    pub(super) pruning: Query<'w, 's, (), With<Pruning>>,
    pub(super) tagged: Query<'w, 's, (), With<Tagged>>,
    pub(super) incremental: Query<'w, 's, &'static IncrementalUsage>,
    pub(super) deps: Query<'w, 's, &'static DepsUsage>,
    pub(super) currents: Query<'w, 's, &'static Current>,
    pub(super) choosing: Query<'w, 's, (), With<Choosing>>,
    pub(super) seed_checked: Query<'w, 's, (), With<SeedChecked>>,
}

#[derive(SystemParam)]
pub(super) struct Candidates<'w, 's> {
    pub(super) caches: Query<
        'w,
        's,
        (Entity, &'static Root, &'static Cwd, &'static ChildOf),
        (With<Cache>, Without<Expanded>),
    >,
    pub(super) artifacts: Query<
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
    >,
    pub(super) increments: Query<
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
    >,
    pub(super) selected: Query<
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
            With<Selected<StorageRuntimePlugin>>,
            Without<Protected>,
            Without<Removed>,
            Without<Queued>,
        ),
    >,
    pub(super) measured: Query<'w, 's, (Entity, &'static Root), Or<(With<Cache>, With<Increment>)>>,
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
    pub(super) paths: Query<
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
    >,
    pub(super) capacities: Query<'w, 's, &'static Capacity>,
    pub(super) tagged: Query<'w, 's, (), With<Tagged>>,
    pub(super) processed: Query<'w, 's, (), With<Processed>>,
    pub(super) removed: Query<'w, 's, (), With<Removed>>,
}
