use std::fs::{File, Metadata};
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, CancelToken, Lane};

use super::jobs::{
    CanonicalPath, Canonicalize, Capture, DirectoryBatch, DirectoryBatchValue, Done, FileBytes,
    Inspect, Open, OpenedFile, PathMetadata, Payload, ReadDirectoryBatch, ReadFile, Remove,
    ToolOutput,
};
use super::{Failed, Loan, Received, Stage, Submitted};
use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;

pub(super) struct StorageIoPlugin;

impl bevy_app::Plugin for StorageIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<Canonicalize, PathBuf>>::default(),
            BlockingTaskPlugin::<Outcome<ReadDirectoryBatch, DirectoryBatchValue>>::default(),
            BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
            BlockingTaskPlugin::<Outcome<Open, Arc<File>>>::default(),
            BlockingTaskPlugin::<Outcome<Remove, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
        ))
        .add_systems(
            Update,
            (
                receive::<Inspect, Option<Metadata>, PathMetadata>,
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
                issue::<Inspect, Option<Metadata>>,
                issue::<Canonicalize, PathBuf>,
                issue::<ReadDirectoryBatch, DirectoryBatchValue>,
                issue::<ReadFile, Vec<u8>>,
                issue::<Open, Arc<File>>,
                issue::<Remove, ()>,
                issue::<Capture, Output>,
            )
                .in_set(Stage::Submit),
        );
    }
}

#[derive(Component)]
pub(super) struct SubmittedParent(pub(super) Entity);

#[derive(Component)]
pub(super) struct Outcome<J, V> {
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
            &super::Root,
        ),
        (
            Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
            Without<Received>,
        ),
    >,
    requests: Query<(&super::Captured, &ChildOf, Option<&Failed>)>,
    attempts: Query<&crate::Attempt>,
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
        (Entity, &J, &super::Root, &ChildOf, &OperationState),
        (
            With<crate::storage_runtime::jobs::Io>,
            With<vmux_ecs::OperationAdmitted>,
            Without<Submitted>,
            Without<vmux_job::BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    loans: Query<&Loan>,
    wake: Res<JobWake>,
    mut submit: BlockingSubmit,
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
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(loan, Vec::new(), complete, wake.0.clone(), None));
        let operation = operation.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((operation, cancel)).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
        }) {
            commands
                .entity(entity)
                .insert((Submitted, SubmittedParent(parent.parent()), flight));
        }
    }
}
