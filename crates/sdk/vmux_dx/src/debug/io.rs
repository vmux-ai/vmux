use std::fs::Metadata;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken, Lane,
};

use super::jobs::{
    AcquireTarget, AcquiredLock, CaptureOutput, CleanupFlight, CleanupQueue, CleanupRoute,
    CloneExecutable, CopyFile, CreateDirectory, CreateTemporary, DirectoryEntries, Done, FileBytes,
    FileDigest, Flight, Guard, HashFile, HashInput, InspectPath, IoValue, LinkPath, PathMetadata,
    Payload, Pending, PendingValue, ProbeOutput, ProbeProcess, Process, ProcessValue,
    ReadDirectory, ReadFile, RemoveDirectory, RemoveFile, RenamePath, RunProcess, SpawnProcess,
    TemporaryValue, ToolOutput, WriteFile,
};
use super::queries::Scope;
use super::state::{CleanupWitness, Optional, Submitted};
use super::{Admitted, Failed, Io, Lease, Owner, Queued, Request, Root, Stage};
use crate::compiler_lint::jobs::{Prepare as CompilerLintPrepare, Read as CompilerLintRead};
use crate::execution::Failure;
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

pub(super) struct DebugIoPlugin;

impl bevy_app::Plugin for DebugIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            (
                BlockingTaskPlugin::<Outcome<CaptureOutput, Output>>::default(),
                BlockingTaskPlugin::<Outcome<ProbeProcess, Result<Output, Failure>>>::default(),
                BlockingTaskPlugin::<Outcome<HashInput, Output>>::default(),
                BlockingTaskPlugin::<Outcome<RemoveDirectory, ()>>::default(),
                BlockingTaskPlugin::<Outcome<CloneExecutable, ()>>::default(),
                BlockingTaskPlugin::<Outcome<CompilerLintPrepare, ()>>::default(),
                BlockingTaskPlugin::<Outcome<CompilerLintRead, Vec<u8>>>::default(),
                BlockingTaskPlugin::<Outcome<SpawnProcess, Arc<Process>>>::default(),
                BlockingTaskPlugin::<Outcome<RunProcess, ()>>::default(),
                BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
                BlockingTaskPlugin::<Outcome<HashFile, String>>::default(),
            ),
            (
                BlockingTaskPlugin::<Outcome<InspectPath, Option<Metadata>>>::default(),
                BlockingTaskPlugin::<Outcome<ReadDirectory, Vec<(PathBuf, Metadata)>>>::default(),
                BlockingTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
                BlockingTaskPlugin::<Outcome<CopyFile, ()>>::default(),
                BlockingTaskPlugin::<Outcome<RemoveFile, ()>>::default(),
                BlockingTaskPlugin::<Outcome<LinkPath, ()>>::default(),
                BlockingTaskPlugin::<Outcome<WriteFile, Arc<Pending>>>::default(),
                BlockingTaskPlugin::<Outcome<RenamePath, ()>>::default(),
                BlockingTaskPlugin::<Outcome<CreateTemporary, Arc<Temporary>>>::default(),
                BlockingTaskPlugin::<Outcome<AcquireTarget, Arc<TargetLock>>>::default(),
            ),
        ))
        .add_observer(queue::<CaptureOutput>)
        .add_observer(queue::<ProbeProcess>)
        .add_observer(queue::<HashInput>)
        .add_observer(queue::<RemoveDirectory>)
        .add_observer(queue::<CloneExecutable>)
        .add_observer(queue::<CompilerLintPrepare>)
        .add_observer(queue::<CompilerLintRead>)
        .add_observer(queue::<SpawnProcess>)
        .add_observer(queue::<RunProcess>)
        .add_observer(queue::<ReadFile>)
        .add_observer(queue::<HashFile>)
        .add_observer(queue::<InspectPath>)
        .add_observer(queue::<ReadDirectory>)
        .add_observer(queue::<CreateDirectory>)
        .add_observer(queue::<CopyFile>)
        .add_observer(queue::<RemoveFile>)
        .add_observer(queue::<LinkPath>)
        .add_observer(queue::<WriteFile>)
        .add_observer(queue::<RenamePath>)
        .add_observer(queue::<CreateTemporary>)
        .add_observer(queue::<AcquireTarget>)
        .add_systems(
            Update,
            (
                (
                    collect::<CaptureOutput, Output, ToolOutput>,
                    collect::<ProbeProcess, Result<Output, Failure>, ProbeOutput>,
                    collect::<HashInput, Output, ToolOutput>,
                    collect::<RemoveDirectory, (), Done>,
                    collect::<CloneExecutable, (), Done>,
                    collect::<CompilerLintPrepare, (), Done>,
                    collect::<CompilerLintRead, Vec<u8>, FileBytes>,
                    collect::<SpawnProcess, Arc<Process>, ProcessValue>,
                    collect::<RunProcess, (), Done>,
                    collect::<ReadFile, Vec<u8>, FileBytes>,
                    collect::<HashFile, String, FileDigest>,
                ),
                (
                    collect::<InspectPath, Option<Metadata>, PathMetadata>,
                    collect::<ReadDirectory, Vec<(PathBuf, Metadata)>, DirectoryEntries>,
                    collect::<CreateDirectory, (), Done>,
                    collect::<CopyFile, (), Done>,
                    collect::<RemoveFile, (), Done>,
                    collect::<LinkPath, (), Done>,
                    collect::<WriteFile, Arc<Pending>, PendingValue>,
                    collect::<RenamePath, (), Done>,
                    collect::<CreateTemporary, Arc<Temporary>, TemporaryValue>,
                    collect::<AcquireTarget, Arc<TargetLock>, AcquiredLock>,
                ),
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (
                (
                    submit::<CaptureOutput, Output>,
                    submit::<ProbeProcess, Result<Output, Failure>>,
                    submit::<HashInput, Output>,
                    submit::<RemoveDirectory, ()>,
                    submit::<CloneExecutable, ()>,
                    submit::<CompilerLintPrepare, ()>,
                    submit::<CompilerLintRead, Vec<u8>>,
                    submit::<SpawnProcess, Arc<Process>>,
                    submit::<RunProcess, ()>,
                    submit::<ReadFile, Vec<u8>>,
                    submit::<HashFile, String>,
                ),
                (
                    submit::<InspectPath, Option<Metadata>>,
                    submit::<ReadDirectory, Vec<(PathBuf, Metadata)>>,
                    submit::<CreateDirectory, ()>,
                    submit::<CopyFile, ()>,
                    submit::<RemoveFile, ()>,
                    submit::<LinkPath, ()>,
                    submit::<WriteFile, Arc<Pending>>,
                    submit::<RenamePath, ()>,
                    submit::<CreateTemporary, Arc<Temporary>>,
                    submit::<AcquireTarget, Arc<TargetLock>>,
                ),
            )
                .in_set(Stage::Submit),
        );
    }
}

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

fn queue<J: Component>(added: On<Add<J>>, mut commands: Commands) {
    commands.entity(added.entity).insert(Queued);
}

fn collect<J, V, D>(
    receipts: Receipts<J, V, D>,
    roots: Query<(Entity, &Root, Option<&Failed>), With<Request>>,
    states: Query<&OperationState, Without<Io>>,
    scope: Scope,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: IoValue + From<V>,
{
    for (entity, outcome, failed_task, submitted_parent, parent, optional) in &receipts {
        let Ok((request, root, failed)) = roots.get(parent.parent()) else {
            continue;
        };
        if !scope.live(request)
            || submitted_parent.0 != parent.parent()
            || failed.is_some()
            || !states
                .get(root.0)
                .is_ok_and(|state| *state == OperationState::Running)
        {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
                .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        let result = match (outcome, failed_task) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        let value = match result {
            Ok(value) => D::from(value),
            Err(error) => {
                commands.entity(request).insert(Failed(error));
                commands
                    .entity(entity)
                    .insert(OperationState::Failed)
                    .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
                continue;
            }
        };
        if let Err(error) = value.validate(optional) {
            commands.entity(request).insert(Failed(error));
            commands
                .entity(entity)
                .insert(OperationState::Failed)
                .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        commands
            .entity(entity)
            .insert((value, OperationState::Succeeded))
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: Accepted<J, V>,
    scope: Scope,
    loans: Loans,
    wake: Res<JobWake>,
    cleanup: Res<CleanupQueue>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken, Arc<Guard>), Error = Failure>,
{
    for (entity, job, parent) in &pending {
        if !scope.live(parent.parent()) {
            continue;
        }
        let Ok(entry) = scope.requests.get(parent.parent()) else {
            continue;
        };
        let root = entry.0.0;
        let mut current = parent.parent();
        let mut target = None;
        let mut temporary = Vec::new();
        loop {
            if let Ok(lease) = loans.leases.get(current) {
                target = lease.0.clone();
            }
            for (directory, owner) in &loans.temporary {
                if owner.parent() == current {
                    temporary.push(directory.0.clone());
                }
            }
            let Ok((req_root, owner, _, _, _, _)) = scope.requests.get(current) else {
                break;
            };
            if owner.0 == req_root.0 {
                break;
            }
            current = owner.0;
        }
        let witness = commands
            .spawn((Root(root), Owner(parent.parent()), CleanupWitness))
            .id();
        let route = CleanupRoute::from_queue(&cleanup, witness, root, wake.0.clone());
        let cleanup_flight = CleanupFlight(route.flight.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(
            target,
            temporary,
            complete,
            wake.0.clone(),
            Some(route),
        ));
        let job = job.clone();
        if !submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((job, cancel, guard.clone())).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
        }) {
            commands.entity(witness).despawn();
            continue;
        }
        commands
            .entity(witness)
            .insert((flight.clone(), cleanup_flight));
        commands.entity(entity).insert((
            Submitted,
            SubmittedParent(parent.parent()),
            Root(root),
            flight,
            OperationState::Running,
        ));
    }
}

type Receipts<'w, 's, J, V, D> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Outcome<J, V>>,
        Option<&'static BlockingTaskFailed<Outcome<J, V>>>,
        &'static SubmittedParent,
        &'static ChildOf,
        Has<Optional>,
    ),
    (
        Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
        Without<D>,
    ),
>;

#[derive(SystemParam)]
struct Loans<'w, 's> {
    leases: Query<'w, 's, &'static Lease>,
    temporary: Query<'w, 's, (&'static TemporaryValue, &'static ChildOf)>,
}

type Accepted<'w, 's, J, V> = Query<
    'w,
    's,
    (Entity, &'static J, &'static ChildOf),
    (
        With<Io>,
        With<Admitted>,
        Without<Submitted>,
        Without<BlockingTaskRunning<Outcome<J, V>>>,
    ),
>;
