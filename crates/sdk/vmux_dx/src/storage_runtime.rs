use std::collections::BTreeMap;
use std::fs::{File, Metadata as FsMetadata};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, OperationAdmitted, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, JobSet, Lane,
};

use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::platform::SignalPending;
use crate::policy::GIB;
use crate::tui::{CleanPreviewed, Notice, NoticeTone, StoragePhase, StorageReported};
use crate::{Attempt, Completion};
use jobs::{
    CanonicalPath, Canonicalize, Capture, DirectoryBatch, DirectoryBatchValue, Done, FileBytes,
    Inspect, Io, Open, OpenedFile, PathMetadata, Payload, ReadDirectoryBatch, ReadFile, Remove,
    ToolOutput,
};
use queries::FactRow;

use state::{
    Anchor, Artifact, Cache, Candidate, Capacity, Checked, Choosing, Complete, Current, DecideSet,
    DecideStep, DepFile, Deps, DepsBuffer, DepsUsage, Expanded, Failed, Increment, Incremental,
    IncrementalUsage, Lock, Metadata, Missing, Observation, Opening, Phase, Processed, Profile,
    Protected, Pruning, PurposeKind, Queued, Received, ReleaseSet, Removed, Root, ScanBatch,
    Search, Seed, SeedChecked, Sent, StorageIoJob, Submitted, SubmittedParent, Tagged, Usage,
};
pub(crate) use state::{Captured, Loan, RequestKind, Stage};

mod apply;
mod cleanup;
mod discovery;
pub mod jobs;
mod measure;
mod prepare;
mod queries;
mod state;

pub(crate) struct StorageRuntimePlugin;

impl bevy_app::Plugin for StorageRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StorageReported>()
            .add_message::<Notice>()
            .add_message::<CleanPreviewed>()
            .add_plugins((
                (
                    BlockingTaskPlugin::<Outcome<Inspect, Option<FsMetadata>>>::default(),
                    BlockingTaskPlugin::<Outcome<Canonicalize, PathBuf>>::default(),
                    BlockingTaskPlugin::<Outcome<ReadDirectoryBatch, DirectoryBatchValue>>::default(
                    ),
                    BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
                    BlockingTaskPlugin::<Outcome<Open, Arc<File>>>::default(),
                    BlockingTaskPlugin::<Outcome<Remove, ()>>::default(),
                    BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
                ),
                prepare::PreparePlugin,
                discovery::DiscoveryPlugin,
                measure::MeasurePlugin,
                cleanup::CleanupPlugin,
                apply::ApplyPlugin,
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
            )
            .add_systems(
                Update,
                (
                    receive::<Inspect, Option<FsMetadata>, PathMetadata>,
                    receive::<Canonicalize, PathBuf, CanonicalPath>,
                    receive::<ReadDirectoryBatch, DirectoryBatchValue, DirectoryBatch>,
                    receive::<ReadFile, Vec<u8>, FileBytes>,
                    receive::<Open, Arc<File>, OpenedFile>,
                    receive::<Remove, (), Done>,
                    receive::<Capture, Output, ToolOutput>,
                )
                    .in_set(Stage::Collect),
            )
            .add_systems(
                Update,
                (
                    issue::<Inspect, Option<FsMetadata>>,
                    issue::<Canonicalize, PathBuf>,
                    issue::<ReadDirectoryBatch, DirectoryBatchValue>,
                    issue::<ReadFile, Vec<u8>>,
                    issue::<Open, Arc<File>>,
                    issue::<Remove, ()>,
                    issue::<Capture, Output>,
                )
                    .in_set(Stage::Submit),
            )
            .add_systems(
                Update,
                (report_deps, report_storage)
                    .chain()
                    .in_set(DecideSet::Report),
            )
            .add_systems(Update, finish.in_set(ReleaseSet::Finish));
    }
}

#[derive(Component, Clone)]
pub(crate) struct Spec {
    pub(super) kind: RequestKind,
    pub(super) profile: Option<String>,
    pub(super) apply: bool,
    pub(super) allowed_targets: Option<Vec<PathBuf>>,
}

impl Spec {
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

    #[cfg(test)]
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

#[derive(Component, Clone, Copy)]
struct Purpose {
    kind: PurposeKind,
    entity: Option<Entity>,
}

impl Purpose {
    fn new(kind: PurposeKind) -> Self {
        Self { kind, entity: None }
    }

    fn targeted(kind: PurposeKind, entity: Entity) -> Self {
        Self {
            kind,
            entity: Some(entity),
        }
    }
}

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

fn receive<J, V, D>(
    results: Query<
        (
            Entity,
            Option<&Outcome<J, V>>,
            Option<&BlockingTaskFailed<Outcome<J, V>>>,
            &SubmittedParent,
            &ChildOf,
            &Root,
        ),
        (
            Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
            Without<Received>,
        ),
    >,
    requests: Query<(&Captured, &ChildOf, Option<&Failed>)>,
    attempts: Query<&Attempt>,
    states: Query<&OperationState>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, outcome, failed, submitted_parent, parent, root) in &results {
        let accepted = requests
            .get(root.0)
            .is_ok_and(|(captured, request_parent, failed)| {
                submitted_parent.0 == parent.parent()
                    && parent.parent() == root.0
                    && request_parent.parent() == captured.root
                    && failed.is_none()
                    && attempts
                        .get(root.0)
                        .is_ok_and(|attempt| attempt.0 == captured.attempt)
                    && states
                        .get(captured.root)
                        .is_ok_and(|state| *state == OperationState::Running)
            });
        if !accepted {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
                .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        match result {
            Ok(value) => {
                commands.entity(entity).insert((
                    D::from(value),
                    Received,
                    OperationState::Succeeded,
                ));
            }
            Err(error) => {
                commands.entity(root.0).insert(Failed(error));
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
        commands
            .entity(entity)
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn issue<J, V>(
    pending: Query<
        (Entity, &J, &Root, &ChildOf, &OperationState),
        (
            With<Io>,
            With<OperationAdmitted>,
            Without<Submitted>,
            Without<BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    loans: Query<&Loan>,
    wake: Res<JobWake>,
    runtime: Res<BlockingRuntime>,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    for (entity, operation, root, parent, state) in &pending {
        if *state != OperationState::Running {
            continue;
        }
        let loan = loans.get(root.0).ok().and_then(|loan| loan.0.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let (flight, operation) = (Flight(complete.clone()), operation.clone());
        let guard = Arc::new(Guard::new(loan, Vec::new(), complete, wake.0.clone(), None));
        let spawned = BlockingTaskSpawned::from((
            &*runtime,
            Some(&*wake),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| Outcome::<J, V> {
                result: Payload::<V>::try_from((operation, cancel)).map(|value| value.0),
                _guard: guard,
                _job: PhantomData,
            },
        ))
        .0;
        if spawned {
            commands
                .entity(entity)
                .insert((Submitted, SubmittedParent(parent.parent()), flight));
        }
    }
}

fn report_deps(
    requests: Query<(Entity, &Spec, &Captured, &Phase), (Without<Complete>, Without<Failed>)>,
    facts: Query<FactRow>,
    capacities: Query<&Capacity>,
    dep_files: Query<(&Root, &ChildOf), (With<DepFile>, With<Queued>)>,
    paths: Query<&Cwd>,
    mut commands: Commands,
) {
    for (entity, request, captured, phase) in &requests {
        if *phase != Phase::Reporting
            || facts.get(captured.root).is_err()
            || capacities.get(entity).is_err()
        {
            continue;
        }
        let apply =
            matches!(request.kind, RequestKind::Preflight | RequestKind::Finish) || request.apply;
        let mut deps = BTreeMap::<&Path, usize>::new();
        for (root, parent) in &dep_files {
            if root.0 == entity
                && let Ok(directory) = paths.get(parent.parent())
            {
                *deps.entry(directory.0.as_path()).or_insert(0) += 1;
            }
        }
        for (directory, count) in deps {
            let text = if apply {
                format!(
                    "Build storage: removed {count} cached files from {}",
                    directory.display()
                )
            } else {
                format!(
                    "Build storage: would remove {count} cached files in {}",
                    directory.display()
                )
            };
            commands.write_message(Notice {
                root: Some(captured.root),
                tone: NoticeTone::Stdout,
                text,
            });
        }
    }
}

fn report_storage(
    requests: Query<(Entity, &Spec, &Captured, &Phase), (Without<Complete>, Without<Failed>)>,
    facts: Query<FactRow>,
    capacities: Query<&Capacity>,
    usages: Query<&Usage>,
    queued: Query<(&Root, &Cwd), With<Queued>>,
    mut commands: Commands,
) {
    for (entity, request, captured, phase) in &requests {
        if *phase != Phase::Reporting {
            continue;
        }
        let Ok((_, _, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let Ok(capacity) = capacities.get(entity) else {
            continue;
        };
        let policy = &storage.policy;
        match request.kind {
            RequestKind::Preflight => {
                if capacity.0 < policy.minimum {
                    commands.write_message(StorageReported {
                        root: captured.root,
                        free_bytes: capacity.0,
                        cache_bytes: None,
                        warning: None,
                        phase: StoragePhase::Preflight,
                        profile: None,
                    });
                    commands.entity(entity).insert(Failed(Failure::message(format!(
                        "Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply",
                        policy.minimum as f64 / GIB as f64
                    ))));
                    continue;
                }
                let warning = (capacity.0 < policy.warning).then(|| {
                    format!(
                        "Build storage: warning, less than {} GiB free",
                        policy.warning as f64 / GIB as f64
                    )
                });
                commands.write_message(StorageReported {
                    root: captured.root,
                    free_bytes: capacity.0,
                    cache_bytes: None,
                    warning,
                    phase: StoragePhase::Preflight,
                    profile: None,
                });
            }
            RequestKind::Finish => {
                let profile = request.profile.clone();
                let warning = (capacity.0 < policy.warning).then(|| {
                    "Build storage: free space remains low; active profiles and distribution artifacts were kept".into()
                });
                commands.write_message(StorageReported {
                    root: captured.root,
                    free_bytes: capacity.0,
                    cache_bytes: None,
                    warning,
                    phase: StoragePhase::Finish,
                    profile,
                });
            }
            RequestKind::Clean | RequestKind::Report => {
                let Ok(usage) = usages.get(entity) else {
                    continue;
                };
                let phase = match request.kind {
                    RequestKind::Report => StoragePhase::Report,
                    RequestKind::Clean if request.apply => StoragePhase::CleanApplied,
                    _ => StoragePhase::CleanPreview,
                };
                commands.write_message(StorageReported {
                    root: captured.root,
                    free_bytes: capacity.0,
                    cache_bytes: Some(usage.0),
                    warning: None,
                    phase,
                    profile: None,
                });
                if matches!(request.kind, RequestKind::Clean) && !request.apply {
                    let targets: Vec<PathBuf> = queued
                        .iter()
                        .filter(|(root, _)| root.0 == entity)
                        .map(|(_, path)| path.0.clone())
                        .collect();
                    commands.write_message(CleanPreviewed {
                        root: captured.root,
                        reclaimable_count: targets.len(),
                        free_bytes: capacity.0,
                        cache_bytes: usage.0,
                        targets,
                    });
                }
            }
            _ => {}
        }
        commands.entity(entity).insert(Complete);
    }
}

fn finish(
    requests: Query<
        (
            Entity,
            &Spec,
            &Captured,
            Option<&ChildOf>,
            Option<&Failed>,
            Option<&Complete>,
        ),
        Without<Sent>,
    >,
    rows: Query<&Root>,
    mut completions: MessageWriter<Completion>,
    mut notices: MessageWriter<Notice>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, captured, _parent, failed, complete) in &requests {
        if failed.is_none() && complete.is_none() || rows.iter().any(|root| root.0 == entity) {
            continue;
        }
        let result = match failed {
            Some(failed)
                if matches!(request.kind, RequestKind::Finish)
                    && SignalPending::from(()).0.is_none() =>
            {
                notices.write(Notice {
                    root: Some(captured.root),
                    tone: NoticeTone::Warning,
                    text: format!(
                        "Build storage: cleanup skipped after successful build: {}",
                        failed.0
                    ),
                });
                Ok(())
            }
            Some(failed) => Err(failed.0.clone()),
            None => Ok(()),
        };
        completions.write(Completion {
            entity,
            context: captured.root,
            attempt: captured.attempt,
            result,
        });
        commands.entity(entity).insert(Sent);
        wake.0.wake_by_ref();
    }
}

#[cfg(test)]
mod tests;
