use std::fs::Metadata;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken, Lane,
};

use super::jobs::Rename;
use super::{Failed, Io, Owner, Received, Request, Stage, Submitted};
use crate::Lease;
use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::storage_runtime::jobs::{
    CanonicalPath, Canonicalize, Capture, DirectoryEntries, Done, Inspect, PathMetadata, Payload,
    ReadDirectory, Remove, ToolOutput,
};

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

type Returned<'w, 's, J, V> = Query<
    'w,
    's,
    (
        Entity,
        &'static Owner,
        &'static ChildOf,
        &'static SubmittedParent,
        Option<&'static Outcome<J, V>>,
        Option<&'static BlockingTaskFailed<Outcome<J, V>>>,
    ),
    (
        Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
        Without<Received>,
    ),
>;

type Queued<'w, 's, J, V> = Query<
    'w,
    's,
    (Entity, &'static Owner, &'static ChildOf, &'static J),
    (
        With<Io>,
        Without<Submitted>,
        Without<BlockingTaskRunning<Outcome<J, V>>>,
    ),
>;

pub(super) struct ResetIoPlugin;

impl bevy_app::Plugin for ResetIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<Canonicalize, PathBuf>>::default(),
            BlockingTaskPlugin::<Outcome<ReadDirectory, Vec<(PathBuf, Metadata)>>>::default(),
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<Remove, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Rename, ()>>::default(),
        ))
        .add_systems(
            Update,
            (
                collect::<Inspect, Option<Metadata>, PathMetadata>,
                collect::<Canonicalize, PathBuf, CanonicalPath>,
                collect::<ReadDirectory, Vec<(PathBuf, Metadata)>, DirectoryEntries>,
                collect::<Capture, Output, ToolOutput>,
                collect::<Remove, (), Done>,
                collect::<Rename, (), Done>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (
                submit::<Inspect, Option<Metadata>>,
                submit::<Canonicalize, PathBuf>,
                submit::<ReadDirectory, Vec<(PathBuf, Metadata)>>,
                submit::<Capture, Output>,
                submit::<Remove, ()>,
                submit::<Rename, ()>,
            )
                .in_set(Stage::Submit),
        );
    }
}

fn collect<J, V, D>(results: Returned<J, V>, mut commands: Commands)
where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed) in &results {
        if parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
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
                commands.entity(owner.0).insert(Failed(error));
            }
        }
        commands
            .entity(entity)
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: Queued<J, V>,
    requests: Query<&Request, Without<Failed>>,
    loans: Query<&Lease>,
    wake: Res<JobWake>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    for (entity, owner, parent, job) in &pending {
        let Ok(request) = requests.get(owner.0) else {
            continue;
        };
        let loan = loans.get(request.context).ok().map(|lease| lease.0.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(loan, Vec::new(), complete, wake.0.clone(), None));
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
        }) {
            commands.entity(entity).insert((
                Submitted,
                SubmittedParent(parent.parent()),
                flight,
                OperationState::Running,
            ));
        }
    }
}
