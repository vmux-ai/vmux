use std::sync::Arc;

use crate::worktree::WorktreeCommand;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{
    AbortRequested, BaseRef, BlockingResultData, BlockingResultDataItem, BlockingResultFilter,
    BranchCreated, CleanupFinished, CreationRevision, Destination, FailStep, Failure, FinishStep,
    Generated, IdentityObserved, Inspect, InspectOutcome, Job, JournalPath, JournalWritten,
    LeaseCheckout, MaterializeSet, MutationAttempted, MutationMade, Phase, Progress,
    RepositoryGuard, RepositoryIdentity, RequestedBranch, RetainStep, RunCommand,
    RunCommandOutcome, StartIo, StorageDirectory, io, lease,
};

pub(super) struct MaterializePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MaterializePhase {
    Evidence,
    Journal,
    Create,
}

impl Plugin for MaterializePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                MaterializePhase::Evidence,
                MaterializePhase::Journal,
                MaterializePhase::Create,
            )
                .chain()
                .in_set(MaterializeSet),
        )
        .add_systems(
            Update,
            (observe_identity, evidence)
                .chain()
                .in_set(MaterializePhase::Evidence),
        )
        .add_systems(
            Update,
            (journal_directory, journal)
                .chain()
                .in_set(MaterializePhase::Journal),
        )
        .add_systems(
            Update,
            (add, created, record_base)
                .chain()
                .in_set(MaterializePhase::Create),
        );
    }
}

fn observe_identity(
    operations: Query<(
        Entity,
        &Destination,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    mut commands: Commands,
) {
    for (operation, destination, checkout, progress, job) in &operations {
        if progress.0 != Phase::ObserveIdentity {
            continue;
        }
        let Some(job) = job else {
            commands.queue(StartIo(operation, Inspect(destination.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        commands.entity(operation).insert(IdentityObserved);
        match (outcome, failed) {
            (Some(InspectOutcome(Ok(Some(metadata)))), _) if metadata.is_dir() => {
                commands
                    .entity(checkout.0)
                    .insert((lease::Identity::from(metadata),));
                commands.queue(FinishStep(operation, job.0, Phase::Evidence));
            }
            (Some(InspectOutcome(Ok(_))), _) => commands.queue(FailStep(
                operation,
                job.0,
                "created checkout identity is unavailable".into(),
            )),
            (Some(InspectOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()))
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()))
            }
            (None, None) => {}
        }
    }
}

fn evidence(
    operations: Query<(
        Entity,
        &vmux_ecs::Uuid,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Destination,
        &RequestedBranch,
        &JournalPath,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
    )>,
    identities: Query<(
        &lease::Identity,
        &lease::InitialRevision,
        Has<lease::DeleteBranch>,
    )>,
    completed: Query<
        BlockingResultData<io::WriteJournalOutcome>,
        BlockingResultFilter<io::WriteJournalOutcome>,
    >,
    lease_owners: Query<&vmux_ecs::OperationTarget, With<lease::Checkout>>,
    mut commands: Commands,
) {
    for (operation, id, repository, guard, destination, branch, journal, checkout, progress, job) in
        &operations
    {
        if progress.0 != Phase::Evidence {
            continue;
        }
        if !lease_owners
            .get(checkout.0)
            .is_ok_and(|owner| owner.entity() == operation)
        {
            commands.entity(operation).insert((
                AbortRequested,
                CleanupFinished,
                Progress(Phase::Complete),
            ));
            continue;
        }
        let Ok((identity, revision, delete)) = identities.get(checkout.0) else {
            commands.queue(RetainStep(
                operation,
                job.map(|job| job.0),
                "checkout evidence is unavailable".into(),
            ));
            continue;
        };
        let Some(job) = job else {
            let data = serde_json::json!({
                "owner": id.0, "repository": repository.0.root, "common_dir": repository.0.common_dir,
                "path": destination.0, "branch": branch.0, "delete_branch": delete,
                "observed_identity": identity, "creation_revision": revision.0,
            });
            let bytes = match serde_json::to_vec(&data) {
                Ok(bytes) => bytes,
                Err(error) => {
                    commands.queue(RetainStep(operation, None, error.to_string()));
                    continue;
                }
            };
            commands.queue(StartIo(
                operation,
                io::WriteJournal {
                    path: journal.0.clone(),
                    staging: journal.0.with_extension("staging"),
                    bytes,
                    guard: Some(Arc::clone(&guard.0)),
                },
            ));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::WriteJournalOutcome(Ok(()))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::Inspect))
            }
            (Some(io::WriteJournalOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()))
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()))
            }
            (None, None) => {}
        }
    }
}

fn journal_directory(
    operations: Query<(Entity, &StorageDirectory, &Progress, Option<&Job>)>,
    completed: Query<
        BlockingResultData<io::CreateDirectoryOutcome>,
        BlockingResultFilter<io::CreateDirectoryOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, storage, progress, job) in &operations {
        if progress.0 != Phase::JournalDirectory {
            continue;
        }
        let path = storage.0.join(".leases");
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, io::CreateDirectory(path)));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::CreateDirectoryOutcome(Ok(()))), _) => {
                commands.entity(operation).insert(JournalPath(path));
                commands.queue(FinishStep(operation, job.0, Phase::Journal));
            }
            (Some(io::CreateDirectoryOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn journal(
    operations: Query<(
        Entity,
        &vmux_ecs::Uuid,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Destination,
        &RequestedBranch,
        &JournalPath,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
        Has<Generated>,
        Has<BranchCreated>,
    )>,
    completed: Query<
        BlockingResultData<io::WriteJournalOutcome>,
        BlockingResultFilter<io::WriteJournalOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (
        operation,
        id,
        repository,
        guard,
        destination,
        branch,
        directory,
        checkout,
        progress,
        job,
        generated,
        created,
    ) in &operations
    {
        if progress.0 != Phase::Journal {
            continue;
        }
        let path = directory.0.join(format!("{}.json", id.0));
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            let data = serde_json::json!({
                "owner": id.0, "repository": repository.0.root, "common_dir": repository.0.common_dir,
                "path": destination.0, "branch": branch.0, "delete_branch": generated || created,
                "observed_identity": serde_json::Value::Null,
            });
            let bytes = match serde_json::to_vec(&data) {
                Ok(bytes) => bytes,
                Err(error) => {
                    commands
                        .entity(operation)
                        .insert((Failure(error.to_string()), Progress(Phase::Complete)));
                    continue;
                }
            };
            commands.queue(StartIo(
                operation,
                io::WriteJournal {
                    path: path.clone(),
                    staging: directory.0.join(format!("{}.staging", id.0)),
                    bytes,
                    guard: Some(Arc::clone(&guard.0)),
                },
            ));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::WriteJournalOutcome(Ok(()))), _) => {
                commands
                    .entity(operation)
                    .insert((JournalPath(path), JournalWritten));
                commands.entity(checkout.0).insert(lease::JournalPath(
                    directory.0.join(format!("{}.json", id.0)),
                ));
                commands.queue(FinishStep(operation, job.0, Phase::Add));
            }
            (Some(io::WriteJournalOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn add(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Destination,
        &RequestedBranch,
        &CreationRevision,
        &Progress,
        Option<&Job>,
        Has<Generated>,
        Has<BranchCreated>,
    )>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (
        operation,
        repository,
        guard,
        destination,
        branch,
        base,
        progress,
        job,
        generated,
        created,
    ) in &operations
    {
        if progress.0 != Phase::Add {
            continue;
        }
        if job.is_none() {
            if stopped.contains(operation) {
                continue;
            }
            let mut arguments = vec![
                "worktree".into(),
                "add".into(),
                destination.0.to_string_lossy().into_owned(),
            ];
            if generated || created {
                arguments.extend(["-b".into(), branch.0.clone(), base.0.clone()]);
            } else {
                arguments.push(branch.0.clone());
            }
            commands.queue(StartIo(
                operation,
                io::Create {
                    command: WorktreeCommand {
                        directory: repository.0.root.clone(),
                        arguments,
                        guard: Some(Arc::clone(&guard.0)),
                    },
                    destination: destination.0.clone(),
                },
            ));
            commands.entity(operation).insert(MutationAttempted);
        }
    }
}

fn created(
    operations: Query<(Entity, &Job, &LeaseCheckout, &Progress)>,
    completed: Query<
        BlockingResultData<io::CreateOutcome>,
        BlockingResultFilter<io::CreateOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, job, checkout, progress) in &operations {
        if progress.0 != Phase::Add {
            continue;
        }
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        commands.entity(operation).insert(IdentityObserved);
        let created = match (outcome, failed) {
            (Some(outcome), _) => &outcome.0,
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        match &created.command {
            Ok((_, _, true)) => {
                commands.entity(operation).insert(MutationMade);
            }
            Ok((_, error, _)) => {
                commands.queue(FailStep(operation, job.0, error.trim().to_string()));
                continue;
            }
            Err(error) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
                continue;
            }
        }
        match &created.directory {
            Ok((guard, metadata)) if metadata.is_dir() => {
                commands.entity(checkout.0).insert((
                    lease::Identity::from(metadata),
                    lease::DirectoryGuard {
                        _directory: Arc::clone(guard),
                    },
                ));
                commands.queue(FinishStep(operation, job.0, Phase::RecordBase));
            }
            Ok(_) => commands.queue(FailStep(
                operation,
                job.0,
                "created checkout is not a directory".into(),
            )),
            Err(error) => commands.queue(FailStep(operation, job.0, error.clone())),
        }
    }
}

fn record_base(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &RequestedBranch,
        &BaseRef,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, guard, branch, base, progress, job) in &operations {
        if progress.0 != Phase::RecordBase {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "config".into(),
                        "--local".into(),
                        format!("branch.{}.vmux-base", branch.0),
                        base.0.clone(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            ));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((_, _, true)))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::Evidence))
            }
            (Some(RunCommandOutcome(Ok((_, error, _)))), _) => {
                commands.queue(FailStep(operation, job.0, error.trim().to_string()))
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.0.clone()))
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()))
            }
            (None, None) => {}
        }
    }
}
