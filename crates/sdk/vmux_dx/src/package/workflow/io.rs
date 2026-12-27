use std::fs::Metadata;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, CancelToken, Lane};

use super::queries::Loans;
use super::state::{AcceptedIo, Failed, Optional, Received, Submitted};
use super::{Scope, Stage, Witness};
use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::package::storage::Payload;
use crate::package::storage::cli_jobs::{CreateTemporary, Directory as TemporaryDirectory};
use crate::package::storage::package_jobs::{Copy, Fingerprint, Hash, Write};
use crate::storage_runtime::jobs::{
    Capture, DirectoryEntries, Done, FileBytes, Inspect, PathMetadata, ReadDirectory, ReadFile,
    ToolOutput,
};
use crate::temporary::Temporary;
use crate::tooling::jobs::CreateDirectory;

pub(super) struct PackageIoPlugin;

impl bevy_app::Plugin for PackageIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
            BlockingTaskPlugin::<Outcome<ReadDirectory, Vec<(PathBuf, Metadata)>>>::default(),
            BlockingTaskPlugin::<Outcome<Hash, String>>::default(),
            BlockingTaskPlugin::<Outcome<Copy, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Write, ()>>::default(),
            BlockingTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
            BlockingTaskPlugin::<Outcome<CreateTemporary, Arc<Temporary>>>::default(),
        ))
        .add_systems(
            Update,
            (
                collect::<Capture, Output, ToolOutput>,
                collect::<Inspect, Option<Metadata>, PathMetadata>,
                collect::<ReadFile, Vec<u8>, FileBytes>,
                collect::<ReadDirectory, Vec<(PathBuf, Metadata)>, DirectoryEntries>,
                collect::<Hash, String, Fingerprint>,
                collect::<Copy, (), Done>,
                collect::<Write, (), Done>,
                collect::<CreateDirectory, (), Done>,
                collect::<CreateTemporary, Arc<Temporary>, TemporaryDirectory>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (
                submit::<Capture, Output>,
                submit::<Inspect, Option<Metadata>>,
                submit::<ReadFile, Vec<u8>>,
                submit::<ReadDirectory, Vec<(PathBuf, Metadata)>>,
                submit::<Hash, String>,
                submit::<Copy, ()>,
                submit::<Write, ()>,
                submit::<CreateDirectory, ()>,
                submit::<CreateTemporary, Arc<Temporary>>,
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

fn collect<J, V, D>(
    results: Query<
        (
            Entity,
            &super::state::Owner,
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
    inputs: Query<&AcceptedIo>,
    scopes: Query<&Scope>,
    failures: Query<(), With<Failed>>,
    optional: Query<(), With<Optional>>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed) in &results {
        let current = inputs.get(entity).is_ok_and(|input| {
            scopes
                .get(owner.0)
                .is_ok_and(|scope| scope.context == input.context && scope.attempt == input.attempt)
        });
        if !current || parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            commands
                .entity(entity)
                .insert((Received, OperationState::Canceled))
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
                commands.entity(entity).insert(D::from(value));
            }
            Err(error) => {
                if !optional.contains(entity) && !failures.contains(owner.0) {
                    commands.entity(owner.0).insert(Failed(error));
                }
            }
        }
        commands
            .entity(entity)
            .insert((Received, OperationState::Succeeded))
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: Query<
        (Entity, &super::state::Owner, &ChildOf, &J),
        (
            With<super::state::Io>,
            Without<Submitted>,
            Without<vmux_job::BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    loans: Loans,
    scopes: Query<&Scope>,
    failures: Query<(), With<Failed>>,
    wake: Res<JobWake>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    let Loans {
        staging,
        keys,
        certificates,
        targets: loans,
        ..
    } = loans;
    for (entity, owner, parent, job) in &pending {
        let Ok(scope) = scopes.get(owner.0) else {
            continue;
        };
        if failures.contains(owner.0) {
            continue;
        };
        let loan = loans.get(scope.context).ok().map(|lease| lease.0.clone());
        let mut temporary = Vec::new();
        if let Ok(value) = staging.get(owner.0) {
            temporary.push(value.0.clone());
        }
        if let Some(value) = keys.directory(owner.0) {
            temporary.push(value.0.clone());
        }
        if let Ok(value) = certificates.get(owner.0) {
            temporary.push(value.0.clone());
        }
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(loan, temporary, complete, wake.0.clone(), None));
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
            Name::new("Native package IO"),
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
