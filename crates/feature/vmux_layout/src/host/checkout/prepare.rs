use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationTarget};
use vmux_git::worktree::WorktreeCommand;
use vmux_job::JobResult;

use super::{
    AbortRequested, BaseRef, BranchSelected, BranchValidated, Canonicalize, Effects, Identify, Job,
    Phase, PrepareSet, Progress, RelativeDirectory, RepositoryGuard, RepositoryIdentity,
    RequestedBranch, Restored, SourceBranch, SourceDirectory, SourceRepository, lease,
};
use crate::driver;

pub(super) struct PreparePlugin;

impl Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                input,
                identity,
                repository,
                lock,
                validate_branch,
                head,
                initial_commit,
                read_head,
            )
                .chain()
                .in_set(PrepareSet),
        );
    }
}

fn input(
    operations: Query<(Entity, &Cwd, &Progress, Option<&Job>), With<Operation>>,
    completed: Query<&JobResult<Canonicalize>>,
    targets: Query<&OperationTarget>,
    mut effects: Effects,
) {
    for (operation, directory, progress, job) in &operations {
        if progress.0 != Phase::Input {
            continue;
        }
        if targets.get(operation).is_err() {
            effects.commands.entity(operation).insert(AbortRequested);
            if job.is_none() {
                continue;
            }
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(operation, Canonicalize(directory.0.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok(path)) => {
                effects
                    .commands
                    .entity(operation)
                    .insert((Cwd(path.clone()), SourceDirectory(path.clone())));
                effects.finish(operation, job.0, Phase::Identity);
            }
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn identity(
    operations: Query<(Entity, &Cwd, &Progress, Option<&Job>), With<Operation>>,
    completed: Query<&JobResult<Identify>>,
    mut effects: Effects,
) {
    for (operation, directory, progress, job) in &operations {
        if progress.0 != Phase::Identity {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(operation, Identify(directory.0.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok(checkout)) => match directory.0.strip_prefix(&checkout.root) {
                Ok(relative) => {
                    effects.commands.entity(operation).insert((
                        RepositoryIdentity(checkout.clone()),
                        RelativeDirectory(relative.to_path_buf()),
                    ));
                    effects.finish(operation, job.0, Phase::Repository);
                }
                Err(_) => effects.fail(
                    operation,
                    job.0,
                    "project directory escapes checkout".into(),
                ),
            },
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn repository(
    operations: Query<(Entity, &RepositoryIdentity, &Progress)>,
    repositories: Query<(Entity, &lease::CommonDirectory), With<lease::Repository>>,
    mut effects: Effects,
) {
    let mut accepted = HashMap::new();
    for (operation, checkout, progress) in &operations {
        if progress.0 != Phase::Repository || effects.stopped.contains(operation) {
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
                    let repository = effects
                        .commands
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
        effects
            .commands
            .entity(operation)
            .insert((SourceRepository(repository), Progress(Phase::Lock)));
    }
}

fn lock(
    operations: Query<(Entity, &RepositoryIdentity, &Progress, Option<&Job>), With<Operation>>,
    completed: Query<&JobResult<driver::checkout::Acquire>>,
    mut effects: Effects,
) {
    for (operation, repository, progress, job) in &operations {
        if progress.0 != Phase::Lock {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(
                operation,
                driver::checkout::Acquire(repository.0.common_dir.clone()),
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok(Some(guard))) => {
                effects
                    .commands
                    .entity(operation)
                    .insert(RepositoryGuard(Arc::clone(guard)));
                effects.finish(operation, job.0, Phase::Head);
            }
            Ok(Ok(None)) => {
                effects.finish(operation, job.0, Phase::LockPause);
                effects.pause_retry(operation);
            }
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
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
    completed: Query<&JobResult<WorktreeCommand>>,
    mut effects: Effects,
) {
    for (operation, repository, guard, branch, progress, job) in &operations {
        if !matches!(progress.0, Phase::Head | Phase::ValidateBranch) {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(
                operation,
                WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "check-ref-format".into(),
                        "--branch".into(),
                        branch.0.clone(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                },
            );
            effects
                .commands
                .entity(operation)
                .insert((Job(task), Progress(Phase::ValidateBranch)));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok((_, _, true))) => {
                effects.commands.entity(operation).insert(BranchValidated);
                effects.finish(operation, job.0, Phase::Head);
            }
            Ok(Ok((_, error, _))) => effects.fail(operation, job.0, error.trim().to_string()),
            Ok(Err(error)) => effects.fail(operation, job.0, error.0.clone()),
            Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn head(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Progress,
        Option<&Job>,
        Has<BranchSelected>,
        Has<Restored>,
    )>,
    completed: Query<&JobResult<WorktreeCommand>>,
    mut effects: Effects,
) {
    for (operation, repository, guard, progress, job, selected, restored) in &operations {
        if progress.0 != Phase::Head {
            continue;
        }
        if restored {
            effects
                .commands
                .entity(operation)
                .insert(Progress(Phase::Registrations));
            continue;
        }
        if selected {
            effects
                .commands
                .entity(operation)
                .insert(Progress(Phase::ReadHead));
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(
                operation,
                WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec!["rev-parse".into(), "--verify".into(), "HEAD".into()],
                    guard: Some(Arc::clone(&guard.0)),
                },
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok((_, _, true))) => effects.finish(operation, job.0, Phase::ReadHead),
            Ok(Ok(_)) => effects.finish(operation, job.0, Phase::InitialCommit),
            Ok(Err(error)) => effects.fail(operation, job.0, error.0.clone()),
            Err(error) => effects.fail(operation, job.0, error.clone()),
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
    completed: Query<&JobResult<WorktreeCommand>>,
    mut effects: Effects,
) {
    for (operation, repository, guard, progress, job) in &operations {
        if progress.0 != Phase::InitialCommit {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(
                operation,
                WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "commit".into(),
                        "--allow-empty".into(),
                        "--no-gpg-sign".into(),
                        "--message".into(),
                        "Initial commit".into(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                },
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok((_, _, true))) => effects.finish(operation, job.0, Phase::ReadHead),
            Ok(Ok((_, error, _))) => effects.fail(operation, job.0, error.trim().to_string()),
            Ok(Err(error)) => effects.fail(operation, job.0, error.0.clone()),
            Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn read_head(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Progress,
        Option<&Job>,
        Has<Restored>,
        Has<BranchSelected>,
    )>,
    completed: Query<&JobResult<WorktreeCommand>>,
    mut effects: Effects,
) {
    for (operation, repository, guard, progress, job, restored, selected) in &operations {
        if !matches!(progress.0, Phase::ReadHead | Phase::ReadDetached) {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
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
            let task = effects.request(
                operation,
                WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments,
                    guard: Some(Arc::clone(&guard.0)),
                },
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok((reference, _, true))) => {
                if progress.0 == Phase::ReadHead {
                    effects
                        .commands
                        .entity(operation)
                        .insert(SourceBranch(reference.trim().to_string()));
                }
                if !restored {
                    effects
                        .commands
                        .entity(operation)
                        .insert(BaseRef(reference.trim().to_string()));
                }
                let next = if selected {
                    Phase::DefaultBase
                } else {
                    Phase::Registrations
                };
                effects.finish(operation, job.0, next);
            }
            Ok(Ok(_)) if progress.0 == Phase::ReadHead => {
                let next = if selected {
                    Phase::DefaultBase
                } else {
                    Phase::ReadDetached
                };
                effects.finish(operation, job.0, next)
            }
            Ok(Ok((_, error, _))) => effects.fail(operation, job.0, error.trim().to_string()),
            Ok(Err(error)) => effects.fail(operation, job.0, error.0.clone()),
            Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}
