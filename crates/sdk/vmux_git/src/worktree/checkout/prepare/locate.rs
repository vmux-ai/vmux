use std::collections::HashMap;
use std::sync::Arc;

use crate::worktree::WorktreeCommand;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationTarget};

use super::super::{
    AbortRequested, BlockingResultData, BlockingResultDataItem, BlockingResultFilter,
    BranchValidated, Canonicalize, CanonicalizeOutcome, FailStep, Failure, FinishStep, Identify,
    IdentifyOutcome, Job, PauseRetry, Phase, Progress, RelativeDirectory, RepositoryGuard,
    RepositoryIdentity, RequestedBranch, RunCommand, RunCommandOutcome, SourceDirectory,
    SourceRepository, StartIo, io, lease,
};
use super::PreparePhase;

pub(super) struct PrepareLocatePlugin;

impl Plugin for PrepareLocatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (input, identity, repository)
                .chain()
                .in_set(PreparePhase::Locate),
        )
        .add_systems(
            Update,
            (lock, validate_branch)
                .chain()
                .in_set(PreparePhase::Acquire),
        );
    }
}

fn input(
    operations: Query<(Entity, &Cwd, &Progress, Option<&Job>), With<Operation>>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    targets: Query<&OperationTarget>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, directory, progress, job) in &operations {
        if progress.0 != Phase::Input {
            continue;
        }
        if targets.get(operation).is_err() {
            commands.entity(operation).insert(AbortRequested);
            if job.is_none() {
                continue;
            }
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, Canonicalize(directory.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                commands
                    .entity(operation)
                    .insert((Cwd(path.clone()), SourceDirectory(path.clone())));
                commands.queue(FinishStep(operation, job.0, Phase::Identity));
            }
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()))
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()))
            }
            (None, None) => {}
        }
    }
}

fn identity(
    operations: Query<(Entity, &Cwd, &Progress, Option<&Job>), With<Operation>>,
    completed: Query<BlockingResultData<IdentifyOutcome>, BlockingResultFilter<IdentifyOutcome>>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, directory, progress, job) in &operations {
        if progress.0 != Phase::Identity {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, Identify(directory.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(IdentifyOutcome(Ok(checkout))), _) => {
                match directory.0.strip_prefix(&checkout.root) {
                    Ok(relative) => {
                        commands.entity(operation).insert((
                            RepositoryIdentity(checkout.clone()),
                            RelativeDirectory(relative.to_path_buf()),
                        ));
                        commands.queue(FinishStep(operation, job.0, Phase::Repository));
                    }
                    Err(_) => commands.queue(FailStep(
                        operation,
                        job.0,
                        "project directory escapes checkout".into(),
                    )),
                }
            }
            (Some(IdentifyOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()))
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()))
            }
            (None, None) => {}
        }
    }
}

fn repository(
    operations: Query<(Entity, &RepositoryIdentity, &Progress)>,
    repositories: Query<(Entity, &lease::CommonDirectory), With<lease::Repository>>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    let mut accepted = HashMap::new();
    for (operation, checkout, progress) in &operations {
        if progress.0 != Phase::Repository || stopped.contains(operation) {
            continue;
        }
        let repository = match repositories
            .iter()
            .find(|(_, directory)| directory.0 == checkout.0.common_dir)
        {
            Some((repository, _)) => repository,
            None => match accepted.get(&checkout.0.common_dir) {
                Some(repository) => *repository,
                None => {
                    let repository = commands
                        .spawn((
                            Name::new("Managed checkout repository"),
                            vmux_ecs::Active,
                            lease::Repository,
                            lease::CommonDirectory(checkout.0.common_dir.clone()),
                            Cwd(checkout.0.common_dir.clone()),
                        ))
                        .id();
                    accepted.insert(checkout.0.common_dir.clone(), repository);
                    repository
                }
            },
        };
        commands
            .entity(operation)
            .insert((SourceRepository(repository), Progress(Phase::Lock)));
    }
}

fn lock(
    operations: Query<(Entity, &RepositoryIdentity, &Progress, Option<&Job>), With<Operation>>,
    completed: Query<
        BlockingResultData<io::AcquireOutcome>,
        BlockingResultFilter<io::AcquireOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, progress, job) in &operations {
        if progress.0 != Phase::Lock {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(
                operation,
                io::Acquire(repository.0.common_dir.clone()),
            ));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::AcquireOutcome(Ok(Some(guard)))), _) => {
                commands
                    .entity(operation)
                    .insert(RepositoryGuard(Arc::clone(guard)));
                commands.queue(FinishStep(operation, job.0, Phase::Head));
            }
            (Some(io::AcquireOutcome(Ok(None))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::LockPause));
                commands.queue(PauseRetry(operation));
            }
            (Some(io::AcquireOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()))
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()))
            }
            (None, None) => {}
        }
    }
}

fn validate_branch(
    operations: Query<
        (
            Entity,
            &RepositoryIdentity,
            &RepositoryGuard,
            &RequestedBranch,
            &Progress,
            Option<&Job>,
        ),
        Without<BranchValidated>,
    >,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, guard, branch, progress, job) in &operations {
        if !matches!(progress.0, Phase::Head | Phase::ValidateBranch) {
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
                        "check-ref-format".into(),
                        "--branch".into(),
                        branch.0.clone(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            ));
            commands
                .entity(operation)
                .insert(Progress(Phase::ValidateBranch));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((_, _, true)))), _) => {
                commands.entity(operation).insert(BranchValidated);
                commands.queue(FinishStep(operation, job.0, Phase::Head));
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
