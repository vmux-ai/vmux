use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_git::worktree::WorktreeCommand;

use vmux_git::worktree::io::{
    BlockingResultData, BlockingResultDataItem, BlockingResultFilter, Canonicalize,
    CanonicalizeOutcome, RunCommand, RunCommandOutcome,
};

use super::ActivationStep;
use super::state::{
    BaseAttempt, ConfiguredBase, DefaultBase, ExecutionDirectory, FailResolution,
    FinishResolutionStep, GitDirectory, ObservedBranch, RelativeProject, ResolutionProgress,
    ResolutionWork, ResolvePhase, ResolvedBase, SpawnResolutionIo, TargetCheckout,
};

pub(super) struct BasePlugin;

impl Plugin for BasePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                ResolutionPhase::Directory,
                ResolutionPhase::DefaultRef,
                ResolutionPhase::ConfiguredRef,
            )
                .chain()
                .in_set(ActivationStep::Base),
        )
        .add_systems(
            Update,
            execution_directory.in_set(ResolutionPhase::Directory),
        )
        .add_systems(
            Update,
            (remote, candidate)
                .chain()
                .in_set(ResolutionPhase::DefaultRef),
        )
        .add_systems(
            Update,
            (configuration, verify)
                .chain()
                .in_set(ResolutionPhase::ConfiguredRef),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ResolutionPhase {
    Directory,
    DefaultRef,
    ConfiguredRef,
}

fn execution_directory(
    operations: Populated<(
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
    mut commands: Commands,
) {
    for (operation, checkout, git, relative, progress, job) in &operations {
        if progress.0 != ResolvePhase::ExecutionDirectory {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Canonicalize(checkout.0.root.join(&relative.0)),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) if path.starts_with(&checkout.0.root) => {
                commands
                    .entity(operation)
                    .insert(ExecutionDirectory(path.clone()));
                let next = if git.0 == checkout.0.common_dir {
                    ResolvePhase::Ready
                } else {
                    ResolvePhase::DefaultBase
                };
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next,
                });
            }
            (Some(CanonicalizeOutcome(Ok(_))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: "project directory escapes checkout".into(),
            }),
            (Some(CanonicalizeOutcome(Err(error))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: error.clone(),
            }),
            (None, Some(failed)) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: failed.error.to_string(),
            }),
            (None, None) => {}
        }
    }
}

fn remote(
    operations: Populated<(
        Entity,
        &TargetCheckout,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, repository, progress, job) in &operations {
        if progress.0 != ResolvePhase::DefaultBase {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec!["symbolic-ref".into(), "refs/remotes/origin/HEAD".into()],
                    guard: None,
                }),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, .. }) = completed.get(job.0) else {
            continue;
        };
        match outcome {
            Some(RunCommandOutcome(Ok((reference, _, true)))) if !reference.trim().is_empty() => {
                commands
                    .entity(operation)
                    .insert(DefaultBase(reference.trim().to_string()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::BaseConfiguration,
                });
            }
            _ => {
                commands.entity(operation).insert(BaseAttempt(0));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::BaseCandidate,
                });
            }
        }
    }
}

fn candidate(
    operations: Populated<(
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
    mut commands: Commands,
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
                commands.entity(operation).insert((
                    DefaultBase(String::new()),
                    ResolutionProgress(ResolvePhase::BaseConfiguration),
                ));
                continue;
            }
        };
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "rev-parse".into(),
                        "--verify".into(),
                        "--quiet".into(),
                        candidate.into(),
                    ],
                    guard: None,
                }),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, .. }) = completed.get(job.0) else {
            continue;
        };
        match outcome {
            Some(RunCommandOutcome(Ok((_, _, true)))) => {
                commands
                    .entity(operation)
                    .insert(DefaultBase(candidate.into()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::BaseConfiguration,
                });
            }
            _ => {
                commands
                    .entity(operation)
                    .insert(BaseAttempt(attempt.0 + 1));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::BaseCandidate,
                });
            }
        }
    }
}

fn configuration(
    operations: Populated<(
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
    mut commands: Commands,
) {
    for (operation, repository, default, branch, progress, job) in &operations {
        if progress.0 != ResolvePhase::BaseConfiguration {
            continue;
        }
        let Some(branch) = branch else {
            commands.entity(operation).insert((
                ResolvedBase::from(default.0.as_str()),
                ResolutionProgress(ResolvePhase::Ready),
            ));
            continue;
        };
        if branch.0.is_empty() {
            commands.entity(operation).insert((
                ResolvedBase::from(default.0.as_str()),
                ResolutionProgress(ResolvePhase::Ready),
            ));
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "config".into(),
                        "--get".into(),
                        format!("branch.{}.vmux-base", branch.0),
                    ],
                    guard: None,
                }),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, .. }) = completed.get(job.0) else {
            continue;
        };
        match outcome {
            Some(RunCommandOutcome(Ok((reference, _, true)))) if !reference.trim().is_empty() => {
                commands
                    .entity(operation)
                    .insert(ConfiguredBase(reference.trim().to_string()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::BaseVerify,
                });
            }
            _ => {
                commands
                    .entity(operation)
                    .insert(ResolvedBase::from(default.0.as_str()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::Ready,
                });
            }
        }
    }
}

fn verify(
    operations: Populated<(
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
    mut commands: Commands,
) {
    for (operation, repository, default, configured, progress, job) in &operations {
        if progress.0 != ResolvePhase::BaseVerify {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "rev-parse".into(),
                        "--verify".into(),
                        "--quiet".into(),
                        configured.0.clone(),
                    ],
                    guard: None,
                }),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, .. }) = completed.get(job.0) else {
            continue;
        };
        let reference = match outcome {
            Some(RunCommandOutcome(Ok((_, _, true)))) => &configured.0,
            _ => &default.0,
        };
        commands
            .entity(operation)
            .insert(ResolvedBase::from(reference.as_str()));
        commands.queue(FinishResolutionStep {
            operation,
            job: job.0,
            next: ResolvePhase::Ready,
        });
    }
}
