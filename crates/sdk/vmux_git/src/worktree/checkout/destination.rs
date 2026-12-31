use std::iter;
use std::path::PathBuf;
use std::sync::Arc;

use crate::state::CheckedOutBranch;
use crate::worktree::WorktreeCommand;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationTarget};

use super::{
    AbortRequested, BlockingResultData, BlockingResultDataItem, BlockingResultFilter,
    BranchCreated, BranchSelected, Canonicalize, CanonicalizeOutcome, CleanupHold, Destination,
    DestinationSet, Existing, FailStep, Failure, FinishStep, Job, LeaseCheckout, LocalBranch,
    PathAttempt, Phase, Progress, Prunable, PrunedRegistration, Registration, RepositoryGuard,
    RepositoryIdentity, RequestedBranch, RestoreMissing, Restored, RunCommand, RunCommandOutcome,
    StartIo, StorageDirectory, StorageRoot, io, lease,
};

pub(super) struct DestinationPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DestinationPhase {
    Inspect,
    Resolve,
    Storage,
}

impl Plugin for DestinationPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                DestinationPhase::Inspect,
                DestinationPhase::Resolve,
                DestinationPhase::Storage,
            )
                .chain()
                .in_set(DestinationSet),
        )
        .add_systems(
            Update,
            (registrations, branches, prune_registration)
                .chain()
                .in_set(DestinationPhase::Inspect),
        )
        .add_systems(
            Update,
            (resume_waiters, destination)
                .chain()
                .in_set(DestinationPhase::Resolve),
        )
        .add_systems(
            Update,
            (storage, canonical_storage)
                .chain()
                .in_set(DestinationPhase::Storage),
        );
    }
}

fn registrations(
    operations: Query<
        (
            Entity,
            &RepositoryIdentity,
            &RepositoryGuard,
            &Progress,
            Option<&Job>,
        ),
        With<Operation>,
    >,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, guard, progress, job) in &operations {
        if progress.0 != Phase::Registrations {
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
                        "worktree".into(),
                        "list".into(),
                        "--porcelain".into(),
                        "-z".into(),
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
            (Some(RunCommandOutcome(Ok((stdout, _, true)))), _) => {
                let mut path = None;
                let mut branch = None;
                let mut prunable = false;
                for field in stdout.split('\0').chain(iter::once("")) {
                    if field.is_empty() {
                        if let Some(path) = path.take() {
                            let mut row = commands.spawn((
                                Name::new("Git worktree registration"),
                                Registration,
                                Cwd(path),
                                ChildOf(operation),
                            ));
                            if let Some(branch) = branch.take() {
                                row.insert(CheckedOutBranch(branch));
                            }
                            if prunable {
                                row.insert(Prunable);
                            }
                        }
                        prunable = false;
                    } else if let Some(value) = field.strip_prefix("worktree ") {
                        path = Some(PathBuf::from(value));
                    } else if let Some(value) = field.strip_prefix("branch refs/heads/") {
                        branch = Some(value.to_string());
                    } else if field == "prunable" || field.starts_with("prunable ") {
                        prunable = true;
                    }
                }
                commands.queue(FinishStep(operation, job.0, Phase::Branches));
            }
            (Some(RunCommandOutcome(Ok((_, stderr, _)))), _) => {
                commands.queue(FailStep(operation, job.0, stderr.trim().to_string()));
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn branches(
    operations: Query<
        (
            Entity,
            &RepositoryIdentity,
            &RepositoryGuard,
            &Progress,
            Option<&Job>,
        ),
        With<Operation>,
    >,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, guard, progress, job) in &operations {
        if progress.0 != Phase::Branches {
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
                        "branch".into(),
                        "--sort=-committerdate".into(),
                        "--format=%(refname:short)".into(),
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
            (Some(RunCommandOutcome(Ok((stdout, _, true)))), _) => {
                for branch in stdout.lines() {
                    if !branch.is_empty() {
                        commands.spawn((
                            Name::new("Git local branch observation"),
                            LocalBranch,
                            CheckedOutBranch(branch.to_string()),
                            ChildOf(operation),
                        ));
                    }
                }
                commands.queue(FinishStep(operation, job.0, Phase::Destination));
            }
            (Some(RunCommandOutcome(Ok((_, stderr, _)))), _) => {
                commands.queue(FailStep(operation, job.0, stderr.trim().to_string()));
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn prune_registration(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Progress,
        Option<&Job>,
        Has<PrunedRegistration>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    observations: Query<(Entity, &ChildOf), Or<(With<Registration>, With<LocalBranch>)>>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, guard, progress, job, pruned) in &operations {
        if progress.0 != Phase::PruneRegistration {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            if pruned {
                commands.entity(operation).insert((
                    Failure("missing registration could not be pruned".into()),
                    Progress(Phase::Complete),
                ));
                continue;
            }
            commands.queue(StartIo(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "worktree".into(),
                        "prune".into(),
                        "--expire".into(),
                        "now".into(),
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
                for (entity, parent) in &observations {
                    if parent.parent() == operation {
                        commands.entity(entity).try_despawn();
                    }
                }
                commands
                    .entity(operation)
                    .insert(PrunedRegistration)
                    .remove::<Existing>();
                commands.queue(FinishStep(operation, job.0, Phase::Registrations));
            }
            (Some(RunCommandOutcome(Ok((_, error, _)))), _) => {
                commands.queue(FailStep(operation, job.0, error.trim().to_string()));
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn resume_waiters(
    operations: Query<(Entity, &Progress, &LeaseCheckout)>,
    states: Query<(&lease::Lease, Option<&OperationTarget>)>,
    holds: Query<(), With<CleanupHold>>,
    observations: Query<(Entity, &ChildOf), Or<(With<Registration>, With<LocalBranch>)>>,
    mut commands: Commands,
) {
    for (operation, progress, checkout) in &operations {
        if progress.0 != Phase::Waiting {
            continue;
        }
        if states.get(checkout.0).is_ok_and(|(state, owner)| {
            matches!(state.0, lease::Phase::Reserved | lease::Phase::Cleaning)
                || owner.is_some_and(|owner| holds.contains(owner.entity()))
        }) {
            continue;
        }
        for (observation, parent) in &observations {
            if parent.parent() == operation {
                commands.entity(observation).try_despawn();
            }
        }
        commands
            .entity(operation)
            .remove::<(LeaseCheckout, RepositoryGuard, Existing)>()
            .insert(Progress(Phase::Identity));
    }
}

fn destination(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &StorageRoot,
        &Progress,
        Option<&RequestedBranch>,
        Has<BranchCreated>,
        Has<BranchSelected>,
        Has<Restored>,
    )>,
    registrations: Query<(&Cwd, Option<&CheckedOutBranch>, &ChildOf), With<Registration>>,
    local: Query<(&CheckedOutBranch, &ChildOf), With<LocalBranch>>,
    mut commands: Commands,
) {
    for (operation, repository, storage, progress, branch, created, selected, restored) in
        &operations
    {
        if progress.0 != Phase::Destination {
            continue;
        }
        if !storage.0.is_absolute() {
            commands.entity(operation).insert((
                Failure("managed worktree root must be absolute".into()),
                Progress(Phase::Complete),
            ));
            continue;
        }
        let matching = branch.and_then(|branch| {
            registrations.iter().find(|(_, seen, parent)| {
                parent.parent() == operation && seen.is_some_and(|seen| seen.0 == branch.0)
            })
        });
        if created
            && (matching.is_some()
                || branch.is_some_and(|branch| {
                    local
                        .iter()
                        .any(|(seen, parent)| parent.parent() == operation && seen.0 == branch.0)
                }))
        {
            commands.entity(operation).insert((
                Failure("Branch already exists or is checked out".into()),
                Progress(Phase::Complete),
            ));
            continue;
        }
        if selected && let Some((path, _, _)) = matching {
            commands.entity(operation).insert((
                Destination(path.0.clone()),
                Existing,
                Progress(Phase::InspectDestination),
            ));
            continue;
        }
        if restored {
            commands
                .entity(operation)
                .insert(StorageDirectory::from((storage, &repository.0)));
            commands
                .entity(operation)
                .insert(Progress(Phase::InspectDestination));
            continue;
        }
        commands.entity(operation).insert((
            StorageDirectory::from((storage, &repository.0)),
            PathAttempt(1),
            Progress(Phase::Storage),
        ));
    }
}

fn storage(
    operations: Query<(Entity, &StorageDirectory, &Progress, Option<&Job>)>,
    completed: Query<
        BlockingResultData<io::CreateDirectoryOutcome>,
        BlockingResultFilter<io::CreateDirectoryOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, storage, progress, job) in &operations {
        if progress.0 != Phase::Storage {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, io::CreateDirectory(storage.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::CreateDirectoryOutcome(Ok(()))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::CanonicalStorage));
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

fn canonical_storage(
    operations: Query<(
        Entity,
        &StorageDirectory,
        &Progress,
        Option<&Job>,
        Has<RestoreMissing>,
    )>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, storage, progress, job, restoring) in &operations {
        if progress.0 != Phase::CanonicalStorage {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, Canonicalize(storage.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                commands
                    .entity(operation)
                    .insert(StorageDirectory(path.clone()));
                let next = if restoring {
                    Phase::NormalizeRecovery
                } else {
                    Phase::ChoosePath
                };
                commands.queue(FinishStep(operation, job.0, next));
            }
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}
