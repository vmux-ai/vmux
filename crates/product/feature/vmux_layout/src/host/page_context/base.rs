use bevy::prelude::*;
use vmux_git::worktree::WorktreeCommand;

use crate::host::checkout::{
    BlockingResultData, BlockingResultFilter, Canonicalize, CanonicalizeOutcome, RunCommand,
    RunCommandOutcome,
};

use super::ActivationStep;
use super::state::{
    BaseAttempt, ConfiguredBase, DefaultBase, ExecutionDirectory, GitDirectory, ObservedBranch,
    RelativeProject, ResolutionEffects, ResolutionProgress, ResolutionWork, ResolvePhase,
    ResolvedBase, TargetCheckout,
};

pub(super) struct BasePlugin;

impl Plugin for BasePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                execution_directory,
                remote,
                candidate,
                configuration,
                verify,
            )
                .chain()
                .in_set(ActivationStep::Base),
        );
    }
}

fn execution_directory(
    operations: Query<(
        Entity,
        &TargetCheckout,
        &GitDirectory,
        &RelativeProject,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    mut effects: ResolutionEffects,
) {
    for (operation, checkout, git, relative, progress, job) in &operations {
        if progress.0 != ResolvePhase::ExecutionDirectory {
            continue;
        }
        let Some(job) = job else {
            let task =
                effects.request_io(operation, Canonicalize(checkout.0.root.join(&relative.0)));
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) if path.starts_with(&checkout.0.root) => {
                effects
                    .commands
                    .entity(operation)
                    .insert(ExecutionDirectory(path.clone()));
                let next = if git.0 == checkout.0.common_dir {
                    ResolvePhase::Ready
                } else {
                    ResolvePhase::DefaultBase
                };
                effects.finish(operation, job.0, next);
            }
            (Some(CanonicalizeOutcome(Ok(_))), _) => effects.fail(
                operation,
                Some(job.0),
                "project directory escapes checkout".into(),
            ),
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                effects.fail(operation, Some(job.0), error.clone())
            }
            (None, Some(failed)) => effects.fail(operation, Some(job.0), failed.error.to_string()),
            (None, None) => {}
        }
    }
}

fn remote(
    operations: Query<(
        Entity,
        &TargetCheckout,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: ResolutionEffects,
) {
    for (operation, repository, progress, job) in &operations {
        if progress.0 != ResolvePhase::DefaultBase {
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec!["symbolic-ref".into(), "refs/remotes/origin/HEAD".into()],
                    guard: None,
                }),
            );
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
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
                effects.finish(operation, job.0, ResolvePhase::BaseConfiguration);
            }
            _ => {
                effects.commands.entity(operation).insert(BaseAttempt(0));
                effects.finish(operation, job.0, ResolvePhase::BaseCandidate);
            }
        }
    }
}

fn candidate(
    operations: Query<(
        Entity,
        &TargetCheckout,
        &BaseAttempt,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: ResolutionEffects,
) {
    for (operation, repository, attempt, progress, job) in &operations {
        if progress.0 != ResolvePhase::BaseCandidate {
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
                    ResolutionProgress(ResolvePhase::BaseConfiguration),
                ));
                continue;
            }
        };
        let Some(job) = job else {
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
                    guard: None,
                }),
            );
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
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
                effects.finish(operation, job.0, ResolvePhase::BaseConfiguration);
            }
            _ => {
                effects
                    .commands
                    .entity(operation)
                    .insert(BaseAttempt(attempt.0 + 1));
                effects.finish(operation, job.0, ResolvePhase::BaseCandidate);
            }
        }
    }
}

fn configuration(
    operations: Query<(
        Entity,
        &TargetCheckout,
        &DefaultBase,
        Option<&ObservedBranch>,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: ResolutionEffects,
) {
    for (operation, repository, default, branch, progress, job) in &operations {
        if progress.0 != ResolvePhase::BaseConfiguration {
            continue;
        }
        let Some(branch) = branch else {
            effects.commands.entity(operation).insert((
                ResolvedBase::native(&default.0),
                ResolutionProgress(ResolvePhase::Ready),
            ));
            continue;
        };
        if branch.0.is_empty() {
            effects.commands.entity(operation).insert((
                ResolvedBase::native(&default.0),
                ResolutionProgress(ResolvePhase::Ready),
            ));
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "config".into(),
                        "--get".into(),
                        format!("branch.{}.vmux-base", branch.0),
                    ],
                    guard: None,
                }),
            );
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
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
                effects.finish(operation, job.0, ResolvePhase::BaseVerify);
            }
            _ => {
                effects
                    .commands
                    .entity(operation)
                    .insert(ResolvedBase::native(&default.0));
                effects.finish(operation, job.0, ResolvePhase::Ready);
            }
        }
    }
}

fn verify(
    operations: Query<(
        Entity,
        &TargetCheckout,
        &DefaultBase,
        &ConfiguredBase,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: ResolutionEffects,
) {
    for (operation, repository, default, configured, progress, job) in &operations {
        if progress.0 != ResolvePhase::BaseVerify {
            continue;
        }
        let Some(job) = job else {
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
                    guard: None,
                }),
            );
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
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
            .insert(ResolvedBase::native(reference));
        effects.finish(operation, job.0, ResolvePhase::Ready);
    }
}
