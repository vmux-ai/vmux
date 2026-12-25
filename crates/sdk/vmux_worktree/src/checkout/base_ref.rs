use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_git::worktree::WorktreeCommand;

use super::{
    BaseAttempt, BaseRef, BaseRefSet, BlockingResultData, BlockingResultFilter, ConfiguredBase,
    DefaultBase, Effects, Job, Phase, Progress, RepositoryGuard, RepositoryIdentity, RunCommand,
    RunCommandOutcome, SourceBranch,
};

pub(super) struct BaseRefPlugin;

impl Plugin for BaseRefPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                base_remote,
                base_candidates,
                base_configuration,
                verify_base,
            )
                .chain()
                .in_set(BaseRefSet),
        );
    }
}

fn base_remote(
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
    mut effects: Effects,
) {
    for (operation, repository, guard, progress, job) in &operations {
        if progress.0 != Phase::DefaultBase {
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
                    arguments: vec!["symbolic-ref".into(), "refs/remotes/origin/HEAD".into()],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, _failed)) = completed.get(job.0) else {
            continue;
        };
        match outcome {
            Some(RunCommandOutcome(Ok((reference, _, true)))) if !reference.trim().is_empty() => {
                effects
                    .commands
                    .entity(operation)
                    .insert(DefaultBase(reference.trim().to_string()));
                effects.finish(operation, job.0, Phase::BaseConfiguration);
            }
            _ => {
                effects.commands.entity(operation).insert(BaseAttempt(0));
                effects.finish(operation, job.0, Phase::BaseCandidates);
            }
        }
    }
}

fn base_candidates(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &BaseAttempt,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: Effects,
) {
    for (operation, repository, guard, attempt, progress, job) in &operations {
        if progress.0 != Phase::BaseCandidates {
            continue;
        }
        let candidate = match attempt.0 {
            0 => "refs/remotes/origin/main",
            1 => "refs/remotes/origin/master",
            2 => "refs/heads/main",
            3 => "refs/heads/master",
            _ => {
                effects.commands.entity(operation).insert((
                    DefaultBase(String::new()),
                    Progress(Phase::BaseConfiguration),
                ));
                continue;
            }
        };
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request_io(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "rev-parse".into(),
                        "--verify".into(),
                        "--quiet".into(),
                        candidate.into(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, _failed)) = completed.get(job.0) else {
            continue;
        };
        match outcome {
            Some(RunCommandOutcome(Ok((_, _, true)))) => {
                effects
                    .commands
                    .entity(operation)
                    .insert(DefaultBase(candidate.into()));
                effects.finish(operation, job.0, Phase::BaseConfiguration);
            }
            _ => {
                effects
                    .commands
                    .entity(operation)
                    .insert(BaseAttempt(attempt.0 + 1));
                effects.finish(operation, job.0, Phase::BaseCandidates);
            }
        }
    }
}

fn base_configuration(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &DefaultBase,
        Option<&SourceBranch>,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: Effects,
) {
    for (operation, repository, guard, default, branch, progress, job) in &operations {
        if progress.0 != Phase::BaseConfiguration {
            continue;
        }
        let Some(branch) = branch else {
            effects
                .commands
                .entity(operation)
                .insert((BaseRef::native(&default.0), Progress(Phase::Registrations)));
            continue;
        };
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request_io(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "config".into(),
                        "--get".into(),
                        format!("branch.{}.vmux-base", branch.0),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, _failed)) = completed.get(job.0) else {
            continue;
        };
        match outcome {
            Some(RunCommandOutcome(Ok((reference, _, true)))) if !reference.trim().is_empty() => {
                effects
                    .commands
                    .entity(operation)
                    .insert(ConfiguredBase(reference.trim().to_string()));
                effects.finish(operation, job.0, Phase::VerifyBase);
            }
            _ => {
                effects
                    .commands
                    .entity(operation)
                    .insert(BaseRef::native(&default.0));
                effects.finish(operation, job.0, Phase::Registrations);
            }
        }
    }
}

fn verify_base(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &DefaultBase,
        &ConfiguredBase,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: Effects,
) {
    for (operation, repository, guard, default, configured, progress, job) in &operations {
        if progress.0 != Phase::VerifyBase {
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
                        "rev-parse".into(),
                        "--verify".into(),
                        "--quiet".into(),
                        configured.0.clone(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, _failed)) = completed.get(job.0) else {
            continue;
        };
        let reference = match outcome {
            Some(RunCommandOutcome(Ok((_, _, true)))) => &configured.0,
            _ => &default.0,
        };
        effects
            .commands
            .entity(operation)
            .insert(BaseRef::native(reference));
        effects.finish(operation, job.0, Phase::Registrations);
    }
}
