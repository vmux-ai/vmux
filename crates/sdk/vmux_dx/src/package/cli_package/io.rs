use std::marker::PhantomData;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken, Lane,
};

use super::{AcceptedIo, Failed, Io, Owner, Received, Scope, Stage, Submitted, Witness};
use crate::Lease;
use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::package::storage::Payload;
use crate::package::storage::cli_jobs::{
    Bytes, CreateTemporary, Directory, ReadArchive, WriteArchive,
};
use crate::storage_runtime::jobs::{Capture, Done, FileBytes, ReadFile, ToolOutput};
use crate::temporary::Temporary;
use crate::tooling::jobs::CreateDirectory;

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

pub(super) struct CliPackageIoPlugin;

impl bevy_app::Plugin for CliPackageIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
            BlockingTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
            BlockingTaskPlugin::<Outcome<CreateTemporary, Arc<Temporary>>>::default(),
            BlockingTaskPlugin::<Outcome<WriteArchive, ()>>::default(),
            BlockingTaskPlugin::<Outcome<ReadArchive, Vec<u8>>>::default(),
        ))
        .add_systems(
            Update,
            (
                collect::<Capture, Output, ToolOutput>,
                collect::<ReadFile, Vec<u8>, FileBytes>,
                collect::<CreateDirectory, (), Done>,
                collect::<CreateTemporary, Arc<Temporary>, Directory>,
                collect::<WriteArchive, (), Done>,
                collect::<ReadArchive, Vec<u8>, Bytes>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (
                submit::<Capture, Output>,
                submit::<ReadFile, Vec<u8>>,
                submit::<CreateDirectory, ()>,
                submit::<CreateTemporary, Arc<Temporary>>,
                submit::<WriteArchive, ()>,
                submit::<ReadArchive, Vec<u8>>,
            )
                .in_set(Stage::Submit),
        );
    }
}

fn collect<J, V, D>(
    results: Query<
        (
            Entity,
            &Owner,
            &ChildOf,
            &SubmittedParent,
            Option<&Outcome<J, V>>,
            Option<&BlockingTaskFailed<Outcome<J, V>>>,
        ),
        (
            Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
            Without<Received>,
        ),
    >,
    accepted: Query<&AcceptedIo>,
    scopes: Query<&Scope>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed) in &results {
        let current = accepted.get(entity).is_ok_and(|input| {
            scopes
                .get(owner.0)
                .is_ok_and(|scope| scope.context == input.context && scope.attempt == input.attempt)
        });
        if !current || parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            commands
                .entity(entity)
                .insert(Received)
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
    pending: Query<
        (Entity, &Owner, &ChildOf, &J),
        (
            With<Io>,
            Without<Submitted>,
            Without<BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    scopes: Query<&Scope, Without<Failed>>,
    staging: Query<&Directory>,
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
        let Ok(scope) = scopes.get(owner.0) else {
            continue;
        };
        let loan = loans.get(scope.context).ok().map(|lease| lease.0.clone());
        let temporary = staging
            .get(owner.0)
            .ok()
            .map(|directory| directory.0.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(
            loan,
            temporary.into_iter().collect(),
            complete,
            wake.0.clone(),
            None,
        ));
        let job = job.clone();
        if !submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
        }) {
            continue;
        }
        commands.spawn((
            Witness {
                owner: owner.0,
                context: scope.context,
            },
            crate::PendingDrain {
                context: scope.context,
            },
            flight.clone(),
            Name::new("Standalone CLI native IO"),
            vmux_ecs::CreatedAt::now(),
        ));
        commands.entity(entity).insert((
            Submitted,
            SubmittedParent(parent.parent()),
            AcceptedIo {
                context: scope.context,
                attempt: scope.attempt,
            },
            flight,
            OperationState::Running,
        ));
    }
}
