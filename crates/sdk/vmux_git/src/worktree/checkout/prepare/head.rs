use std::sync::Arc;

use crate::worktree::WorktreeCommand;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::super::{
    AbortRequested, BaseRef, BlockingResultData, BlockingResultDataItem, BlockingResultFilter,
    BranchSelected, FailStep, Failure, FinishStep, Job, Phase, Progress, RepositoryGuard,
    RepositoryIdentity, Restored, RunCommand, RunCommandOutcome, SourceBranch, StartIo,
};
use super::PreparePhase;

pub(super) struct PrepareHeadPlugin;

impl Plugin for PrepareHeadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (verify, initial_commit, read)
                .chain()
                .in_set(PreparePhase::Head),
        );
    }
}

fn verify(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Progress,
        Option<&Job>,
        Has<BranchSelected>,
        Has<Restored>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, guard, progress, job, selected, restored) in &operations {
        if progress.0 != Phase::Head {
            continue;
        }
        if restored {
            commands
                .entity(operation)
                .insert(Progress(Phase::Registrations));
            continue;
        }
        if selected {
            commands.entity(operation).insert(Progress(Phase::ReadHead));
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
                    arguments: vec!["rev-parse".into(), "--verify".into(), "HEAD".into()],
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
                commands.queue(FinishStep(operation, job.0, Phase::ReadHead))
            }
            (Some(RunCommandOutcome(Ok(_))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::InitialCommit))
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

fn initial_commit(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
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
    for (operation, repository, guard, progress, job) in &operations {
        if progress.0 != Phase::InitialCommit {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            let arguments = vec![
                "commit".into(),
                "--allow-empty".into(),
                "--no-gpg-sign".into(),
                "--message".into(),
                "Initial commit".into(),
            ];
            let command = WorktreeCommand {
                directory: repository.0.root.clone(),
                arguments,
                guard: Some(Arc::clone(&guard.0)),
            };
            commands.queue(StartIo(operation, RunCommand(command)));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((_, _, true)))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::ReadHead))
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

fn read(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Progress,
        Option<&Job>,
        Has<Restored>,
        Has<BranchSelected>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, guard, progress, job, restored, selected) in &operations {
        if !matches!(progress.0, Phase::ReadHead | Phase::ReadDetached) {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            let arguments = if progress.0 == Phase::ReadDetached {
                vec!["rev-parse".into(), "--short".into(), "HEAD".into()]
            } else {
                vec![
                    "symbolic-ref".into(),
                    "--quiet".into(),
                    "--short".into(),
                    "HEAD".into(),
                ]
            };
            commands.queue(StartIo(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments,
                    guard: Some(Arc::clone(&guard.0)),
                }),
            ));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((reference, _, true)))), _) => {
                if progress.0 == Phase::ReadHead {
                    commands
                        .entity(operation)
                        .insert(SourceBranch(reference.trim().to_string()));
                }
                if !restored {
                    commands
                        .entity(operation)
                        .insert(BaseRef(reference.trim().to_string()));
                }
                let next = if selected {
                    Phase::DefaultBase
                } else {
                    Phase::Registrations
                };
                commands.queue(FinishStep(operation, job.0, next));
            }
            (Some(RunCommandOutcome(Ok(_))), _) if progress.0 == Phase::ReadHead => {
                let next = if selected {
                    Phase::DefaultBase
                } else {
                    Phase::ReadDetached
                };
                commands.queue(FinishStep(operation, job.0, next));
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
