use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::Cwd;
use vmux_git::worktree::WorktreeCommand;

use vmux_git::worktree::io::{
    BlockingResultData, BlockingResultDataItem, BlockingResultFilter, Canonicalize,
    CanonicalizeOutcome, Identify, IdentifyOutcome, RunCommand, RunCommandOutcome,
};

use super::ActivationStep;
use super::state::{
    FailResolution, FinishResolutionStep, GitDirectory, MainProject, ObservedBranch,
    ProjectActivation, RelativeProject, RepositoryRoot, ResolutionProgress, ResolutionWork,
    ResolvePhase, SpawnResolutionIo, TargetCheckout,
};

pub(super) struct RepositoryPlugin;

impl Plugin for RepositoryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (InspectPhase::Metadata, InspectPhase::Root)
                .chain()
                .in_set(ActivationStep::Repository),
        )
        .add_systems(
            Update,
            (source_info, head, git_directory)
                .chain()
                .in_set(InspectPhase::Metadata),
        )
        .add_systems(
            Update,
            (
                project_root,
                configured_project_root,
                canonical_project_root,
            )
                .chain()
                .in_set(InspectPhase::Root),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InspectPhase {
    Metadata,
    Root,
}

fn source_info(
    operations: Populated<(
        Entity,
        &Cwd,
        &TargetCheckout,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<BlockingResultData<IdentifyOutcome>, BlockingResultFilter<IdentifyOutcome>>,
    mut commands: Commands,
) {
    for (operation, directory, checkout, progress, job) in &operations {
        if progress.0 != ResolvePhase::SourceInfo {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Identify(directory.0.clone()),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(IdentifyOutcome(Ok(source))), _)
                if source.common_dir == checkout.0.common_dir =>
            {
                let Ok(relative) = directory.0.strip_prefix(&source.root) else {
                    commands.queue(FailResolution {
                        operation,
                        job: Some(job.0),
                        error: "project directory is outside its checkout".into(),
                    });
                    continue;
                };
                commands
                    .entity(operation)
                    .insert(RelativeProject(relative.to_path_buf()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::Head,
                });
            }
            (Some(IdentifyOutcome(Ok(_))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: "worktree belongs to a different repository".into(),
            }),
            (Some(IdentifyOutcome(Err(error))), _) => commands.queue(FailResolution {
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

fn head(
    operations: Populated<(
        Entity,
        &TargetCheckout,
        &ProjectActivation,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, checkout, request, progress, job) in &operations {
        if progress.0 != ResolvePhase::Head {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: RunCommand(WorktreeCommand {
                    directory: checkout.0.root.clone(),
                    arguments: vec!["status".into(), "--porcelain=v2".into(), "--branch".into()],
                    guard: None,
                }),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((output, _, true)))), _) => {
                let mut branch = String::new();
                for line in output.lines() {
                    if let Some(value) = line.strip_prefix("# branch.head ")
                        && value != "(detached)"
                    {
                        branch = value.into();
                        break;
                    }
                }
                if !request.branch.is_empty() && request.branch != branch {
                    commands.queue(FailResolution {
                        operation,
                        job: Some(job.0),
                        error: format!(
                            "branch {} is no longer checked out at {}",
                            request.branch,
                            checkout.0.root.display()
                        ),
                    });
                    continue;
                }
                commands.entity(operation).insert(ObservedBranch(branch));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::GitDirectory,
                });
            }
            (Some(RunCommandOutcome(Ok((_, error, _)))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: error.trim().into(),
            }),
            (Some(RunCommandOutcome(Err(error))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: error.0.clone(),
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

fn git_directory(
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
    for (operation, checkout, progress, job) in &operations {
        if progress.0 != ResolvePhase::GitDirectory {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: RunCommand(WorktreeCommand {
                    directory: checkout.0.root.clone(),
                    arguments: vec!["rev-parse".into(), "--absolute-git-dir".into()],
                    guard: None,
                }),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((path, _, true)))), _) => {
                commands
                    .entity(operation)
                    .insert(GitDirectory(PathBuf::from(
                        path.strip_suffix('\n').unwrap_or(path),
                    )));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::ProjectRoot,
                });
            }
            (Some(RunCommandOutcome(Ok((_, error, _)))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: error.trim().into(),
            }),
            (Some(RunCommandOutcome(Err(error))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: error.0.clone(),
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

fn project_root(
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
    for (operation, checkout, progress, job) in &operations {
        if progress.0 != ResolvePhase::ProjectRoot {
            continue;
        }
        if checkout
            .0
            .common_dir
            .file_name()
            .is_some_and(|name| name == ".git")
        {
            let root = checkout.0.common_dir.parent().unwrap_or(&checkout.0.root);
            commands.entity(operation).insert((
                MainProject(root.to_path_buf()),
                ResolutionProgress(ResolvePhase::CanonicalProjectRoot),
            ));
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: RunCommand(WorktreeCommand {
                    directory: checkout.0.root.clone(),
                    arguments: vec![
                        "--git-dir".into(),
                        checkout.0.common_dir.to_string_lossy().into_owned(),
                        "config".into(),
                        "--path".into(),
                        "--get".into(),
                        "core.worktree".into(),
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
            Some(RunCommandOutcome(Ok((root, _, true)))) if !root.trim().is_empty() => {
                let mut root = PathBuf::from(root.strip_suffix('\n').unwrap_or(root));
                if !root.is_absolute() {
                    root = checkout.0.common_dir.join(root);
                }
                commands.entity(operation).insert(MainProject(root));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::ConfiguredProjectRoot,
                });
            }
            _ => {
                commands
                    .entity(operation)
                    .insert(MainProject(checkout.0.root.clone()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::CanonicalProjectRoot,
                });
            }
        }
    }
}

fn configured_project_root(
    operations: Populated<(
        Entity,
        &MainProject,
        &TargetCheckout,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, root, checkout, progress, job) in &operations {
        if progress.0 != ResolvePhase::ConfiguredProjectRoot {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Canonicalize(root.0.clone()),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, .. }) = completed.get(job.0) else {
            continue;
        };
        let root = match outcome {
            Some(CanonicalizeOutcome(Ok(root))) => root.clone(),
            _ => checkout.0.root.clone(),
        };
        commands.entity(operation).insert(MainProject(root));
        commands.queue(FinishResolutionStep {
            operation,
            job: job.0,
            next: ResolvePhase::CanonicalProjectRoot,
        });
    }
}

fn canonical_project_root(
    operations: Populated<(
        Entity,
        &MainProject,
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
    for (operation, root, relative, progress, job) in &operations {
        if progress.0 != ResolvePhase::CanonicalProjectRoot {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Canonicalize(root.0.join(&relative.0)),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                commands
                    .entity(operation)
                    .insert((RepositoryRoot(root.0.clone()), MainProject(path.clone())));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::ExecutionDirectory,
                });
            }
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
