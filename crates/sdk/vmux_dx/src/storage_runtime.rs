use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Operation as WorkOperation, OperationPlugin, OperationPolicy, OperationTarget};
use vmux_job::JobSet;

use crate::driver::storage::{
    Canonicalize, Capture, DirectoryCursor, Inspect, Open, ReadDirectoryBatch, ReadFile, Remove,
    StorageJob,
};
use crate::execution::Failure;

mod apply;
mod cleanup;
mod completion;
mod discovery;
mod io;
mod measure;
mod notices;
mod prepare;
mod queries;

pub(crate) struct StorageRuntimePlugin;

impl bevy_app::Plugin for StorageRuntimePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        app.add_message::<crate::tui::StorageReported>()
            .add_message::<crate::tui::Notice>()
            .add_message::<crate::tui::CleanPreviewed>()
            .add_plugins((
                (
                    io::IoPlugin::<Inspect>::default(),
                    io::IoPlugin::<Canonicalize>::default(),
                    io::IoPlugin::<ReadDirectoryBatch>::default(),
                    io::IoPlugin::<ReadFile>::default(),
                    io::IoPlugin::<Open>::default(),
                    io::IoPlugin::<Remove>::default(),
                    io::IoPlugin::<Capture>::default(),
                ),
                prepare::PreparePlugin,
                discovery::DiscoveryPlugin,
                measure::MeasurePlugin,
                cleanup::CleanupPlugin,
                apply::ApplyPlugin,
                completion::StorageCompletionPlugin,
            ))
            .configure_sets(
                Update,
                (
                    (
                        Stage::Collect,
                        Stage::Decide,
                        Stage::Admit,
                        Stage::Submit,
                        Stage::Release,
                    )
                        .chain()
                        .in_set(JobSet::Apply)
                        .after(crate::Stage::Execute),
                    (DecideSet::Core, DecideSet::Report, DecideSet::Wake)
                        .chain()
                        .in_set(Stage::Decide),
                    (
                        DecideStep::Prepare,
                        DecideStep::Discover,
                        DecideStep::Measure,
                        DecideStep::Cleanup,
                        DecideStep::Apply,
                    )
                        .chain()
                        .in_set(DecideSet::Core),
                    (ReleaseSet::Release, ReleaseSet::Finish)
                        .chain()
                        .in_set(Stage::Release),
                ),
            );
    }
}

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

#[derive(Component, Clone)]
pub(crate) struct Request {
    pub(super) kind: RequestKind,
    pub(super) profile: Option<String>,
    pub(super) apply: bool,
    pub(super) allowed_targets: Option<Vec<PathBuf>>,
}

impl Request {
    pub(crate) fn new(kind: RequestKind) -> Self {
        Self {
            kind,
            profile: None,
            apply: false,
            allowed_targets: None,
        }
    }

    pub(crate) fn finish(profile: String) -> Self {
        Self {
            kind: RequestKind::Finish,
            profile: Some(profile),
            apply: false,
            allowed_targets: None,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn clean(apply: bool) -> Self {
        Self::clean_targets(apply, None)
    }

    pub(crate) fn clean_targets(apply: bool, allowed_targets: Option<Vec<PathBuf>>) -> Self {
        Self {
            kind: RequestKind::Clean,
            profile: None,
            apply,
            allowed_targets,
        }
    }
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
        Self(ReadDirectoryBatch::DEFAULT_BATCH)
    }
}

#[derive(Component, Default)]
pub(super) struct DepsBuffer(pub(super) Vec<(PathBuf, std::fs::Metadata)>);

#[derive(Component)]
pub(crate) struct Loan(pub Option<Arc<crate::target_lock::TargetLock>>);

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
pub(super) struct Received;

#[derive(Component, Clone, Copy)]
pub(super) struct Purpose {
    kind: PurposeKind,
    entity: Option<Entity>,
}

impl Purpose {
    pub(super) fn new(kind: PurposeKind) -> Self {
        Self { kind, entity: None }
    }

    pub(super) fn targeted(kind: PurposeKind, entity: Entity) -> Self {
        Self {
            kind,
            entity: Some(entity),
        }
    }

    pub(super) fn target(&self, kind: PurposeKind) -> Option<&Entity> {
        if self.kind != kind {
            return None;
        }
        self.entity.as_ref()
    }

    pub(super) fn is(&self, kind: PurposeKind) -> bool {
        self.kind == kind && self.entity.is_none()
    }
}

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
pub(super) struct Metadata(pub(super) std::fs::Metadata);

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
pub(super) struct Selected;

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

#[derive(SystemParam)]
pub(super) struct IoWriter<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
    pub(super) notices: MessageWriter<'w, crate::tui::Notice>,
}

impl IoWriter<'_, '_> {
    pub(super) fn fail(&mut self, entity: Entity, failure: Failure) {
        self.commands.entity(entity).insert(Failed(failure));
    }

    pub(super) fn request<J: StorageJob>(&mut self, job: J, root: Entity, purpose: Purpose) {
        self.commands.spawn((
            WorkOperation::bundle("dx.storage.io").unwrap(),
            OperationTarget::new(root),
            OperationPolicy::SerializePerTarget,
            job,
            purpose,
            Root(root),
            ChildOf(root),
        ));
    }

    pub(super) fn request_batch(
        &mut self,
        path: PathBuf,
        cursor: Option<DirectoryCursor>,
        batch: usize,
        root: Entity,
        purpose: Purpose,
    ) {
        self.request(
            ReadDirectoryBatch {
                path,
                cursor,
                batch,
            },
            root,
            purpose,
        );
    }
}

#[cfg(test)]
mod tests;
