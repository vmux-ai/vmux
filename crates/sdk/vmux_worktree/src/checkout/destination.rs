use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationTarget};
use vmux_git::state::CheckedOutBranch;
use vmux_git::worktree::WorktreeCommand;

use super::{
    BlockingResultData, BlockingResultFilter, BranchCreated, BranchSelected, Canonicalize,
    CanonicalizeOutcome, CleanupHold, Destination, DestinationSet, Effects, Existing, Failure, Job,
    LeaseCheckout, LocalBranch, PathAttempt, Phase, Progress, Prunable, PrunedRegistration,
    Registration, RepositoryGuard, RepositoryIdentity, RequestedBranch, RestoreMissing, Restored,
    RunCommand, RunCommandOutcome, StorageDirectory, StorageRoot, io, lease,
};

pub(super) struct DestinationPlugin;

impl Plugin for DestinationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                registrations,
                branches,
                prune_registration,
                resume_waiters,
                destination,
                storage,
                canonical_storage,
            )
                .chain()
                .in_set(DestinationSet),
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
    mut effects: Effects,
) {
    for (operation, repository, guard, progress, job) in &operations {
        if progress.0 != Phase::Registrations {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request_io(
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
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((stdout, _, true)))), _) => {
                let mut path = None;
                let mut branch = None;
                let mut prunable = false;
                for field in stdout.split('\0').chain(std::iter::once("")) {
                    if field.is_empty() {
                        if let Some(path) = path.take() {
                            let mut row = effects.commands.spawn((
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
                effects.finish(operation, job.0, Phase::Branches);
            }
            (Some(RunCommandOutcome(Ok((_, stderr, _)))), _) => {
                effects.fail(operation, job.0, stderr.trim().to_string())
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                effects.fail(operation, job.0, error.0.clone())
            }
            (None, Some(failed)) => effects.fail(operation, job.0, failed.error.to_string()),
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
    mut effects: Effects,
) {
    for (operation, repository, guard, progress, job) in &operations {
        if progress.0 != Phase::Branches {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request_io(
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
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((stdout, _, true)))), _) => {
                for branch in stdout.lines() {
                    if !branch.is_empty() {
                        effects.commands.spawn((
                            Name::new("Git local branch observation"),
                            LocalBranch,
                            CheckedOutBranch(branch.to_string()),
                            ChildOf(operation),
                        ));
                    }
                }
                effects.finish(operation, job.0, Phase::Destination);
            }
            (Some(RunCommandOutcome(Ok((_, stderr, _)))), _) => {
                effects.fail(operation, job.0, stderr.trim().to_string())
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                effects.fail(operation, job.0, error.0.clone())
            }
            (None, Some(failed)) => effects.fail(operation, job.0, failed.error.to_string()),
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
    mut effects: Effects,
) {
    for (operation, repository, guard, progress, job, pruned) in &operations {
        if progress.0 != Phase::PruneRegistration {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            if pruned {
                effects.commands.entity(operation).insert((
                    Failure("missing registration could not be pruned".into()),
                    Progress(Phase::Complete),
                ));
                continue;
            }
            let task = effects.request_io(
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
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((_, _, true)))), _) => {
                for (entity, parent) in &observations {
                    if parent.parent() == operation {
                        effects.commands.entity(entity).try_despawn();
                    }
                }
                effects
                    .commands
                    .entity(operation)
                    .insert(PrunedRegistration)
                    .remove::<Existing>();
                effects.finish(operation, job.0, Phase::Registrations);
            }
            (Some(RunCommandOutcome(Ok((_, error, _)))), _) => {
                effects.fail(operation, job.0, error.trim().to_string())
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                effects.fail(operation, job.0, error.0.clone())
            }
            (None, Some(failed)) => effects.fail(operation, job.0, failed.error.to_string()),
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
    mut effects: Effects,
) {
    for (operation, repository, storage, progress, branch, created, selected, restored) in
        &operations
    {
        if progress.0 != Phase::Destination {
            continue;
        }
        if !storage.0.is_absolute() {
            effects.commands.entity(operation).insert((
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
            effects.commands.entity(operation).insert((
                Failure("Branch already exists or is checked out".into()),
                Progress(Phase::Complete),
            ));
            continue;
        }
        if selected && let Some((path, _, _)) = matching {
            effects.commands.entity(operation).insert((
                Destination(path.0.clone()),
                Existing,
                Progress(Phase::InspectDestination),
            ));
            continue;
        }
        if restored {
            effects
                .commands
                .entity(operation)
                .insert(StorageDirectory::from((storage, &repository.0)));
            effects
                .commands
                .entity(operation)
                .insert(Progress(Phase::InspectDestination));
            continue;
        }
        effects.commands.entity(operation).insert((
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
    mut effects: Effects,
) {
    for (operation, storage, progress, job) in &operations {
        if progress.0 != Phase::Storage {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request_io(operation, io::CreateDirectory(storage.0.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::CreateDirectoryOutcome(Ok(()))), _) => {
                effects.finish(operation, job.0, Phase::CanonicalStorage)
            }
            (Some(io::CreateDirectoryOutcome(Err(error))), _) => {
                effects.fail(operation, job.0, error.clone())
            }
            (None, Some(failed)) => effects.fail(operation, job.0, failed.error.to_string()),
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
    mut effects: Effects,
) {
    for (operation, storage, progress, job, restoring) in &operations {
        if progress.0 != Phase::CanonicalStorage {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request_io(operation, Canonicalize(storage.0.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                effects
                    .commands
                    .entity(operation)
                    .insert(StorageDirectory(path.clone()));
                let next = if restoring {
                    Phase::NormalizeRecovery
                } else {
                    Phase::ChoosePath
                };
                effects.finish(operation, job.0, next);
            }
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                effects.fail(operation, job.0, error.clone())
            }
            (None, Some(failed)) => effects.fail(operation, job.0, failed.error.to_string()),
            (None, None) => {}
        }
    }
}
