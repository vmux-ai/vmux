use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationTarget;
use vmux_git::worktree::WorktreeCommand;

use super::super::{
    CleanupFinished, Destination, Effects, Job, JournalPath, LeaseCheckout, Phase, Progress,
    RepositoryGuard, RepositoryIdentity, RequestedBranch, RetainedReason, custody, io, lease,
};
use super::FinalizeSet;
use crate::platform::{Host, WorktreePlatform};

pub(super) struct FinalizePlugin;

impl Plugin for FinalizePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                references,
                reference_results,
                review_references,
                remove,
                branch,
                retain,
            )
                .chain()
                .in_set(FinalizeSet),
        );
    }
}

#[derive(Component)]
struct ReferenceObservation {
    referenced: bool,
    observed_guard: bool,
}

#[derive(Component)]
struct ReferenceAttempts(u8);

fn references(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Destination,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
    )>,
    directories: Query<&lease::DirectoryGuard>,
    mut effects: Effects,
) {
    for (operation, repository, guard, destination, checkout, progress, job) in &operations {
        if progress.0 != Phase::CleanupReferences {
            continue;
        }
        let Ok(_) = directories.get(checkout.0) else {
            effects.retain(
                operation,
                None,
                "checkout directory handle is unavailable".into(),
            );
            continue;
        };
        if job.is_none() {
            let task = effects.request_io(
                operation,
                io::References {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "-n".into(),
                        "-P".into(),
                        "-F0pfn".into(),
                        "-a".into(),
                        "+D".into(),
                        destination.0.to_string_lossy().into_owned(),
                    ],
                    guard: Arc::clone(&guard.0),
                },
            );
            effects.commands.entity(operation).insert(Job(task));
        }
    }
}

fn reference_results(
    operations: Query<(Entity, &LeaseCheckout, &Progress, &Job)>,
    directories: Query<&lease::DirectoryGuard>,
    completed: Query<
        io::BlockingResultData<io::ReferencesOutcome>,
        io::BlockingResultFilter<io::ReferencesOutcome>,
    >,
    mut effects: Effects,
) {
    for (operation, checkout, progress, job) in &operations {
        if progress.0 != Phase::CleanupReferences {
            continue;
        }
        let Ok(directory) = directories.get(checkout.0) else {
            effects.retain(
                operation,
                Some(job.0),
                "checkout directory handle is unavailable".into(),
            );
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        let output = match (outcome, failed) {
            (Some(io::ReferencesOutcome(Ok(output))), _) => output,
            (Some(io::ReferencesOutcome(Err(error))), _) => {
                effects.retain(operation, Some(job.0), error.clone());
                continue;
            }
            (None, Some(failed)) => {
                effects.retain(operation, Some(job.0), failed.error.to_string());
                continue;
            }
            (None, None) => continue,
        };
        if !output.stderr.is_empty()
            || output
                .status
                .code()
                .is_none_or(|code| code != 0 && code != 1)
        {
            effects.retain(
                operation,
                Some(job.0),
                format!(
                    "native checkout references could not be inspected: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            );
            continue;
        }
        let own_pid = std::process::id();
        let own_fd = Host::file_descriptor_id(&directory._directory);
        let mut pid = None;
        let mut descriptor = None;
        let mut referenced = false;
        let mut observed_guard = false;
        for field in output.stdout.split(|byte| *byte == 0) {
            let field = match std::str::from_utf8(field) {
                Ok(field) => field.trim_start_matches('\n'),
                Err(_) => {
                    referenced = true;
                    break;
                }
            };
            if let Some(value) = field.strip_prefix('p') {
                pid = value.parse::<u32>().ok();
                descriptor = None;
            } else if let Some(value) = field.strip_prefix('f') {
                descriptor = Some(value);
            } else if field.starts_with('n') {
                if pid == Some(own_pid) && descriptor.is_some() && descriptor == own_fd.as_deref() {
                    observed_guard = true;
                } else {
                    referenced = true;
                    break;
                }
            }
        }
        effects
            .commands
            .entity(operation)
            .insert(ReferenceObservation {
                referenced,
                observed_guard,
            });
        effects.finish(operation, job.0, Phase::CleanupReferenceReview);
    }
}

fn review_references(
    operations: Query<(
        Entity,
        &Progress,
        &ReferenceObservation,
        Option<&ReferenceAttempts>,
    )>,
    mut effects: Effects,
) {
    for (operation, progress, observation, attempts) in &operations {
        if progress.0 != Phase::CleanupReferenceReview {
            continue;
        }
        effects
            .commands
            .entity(operation)
            .remove::<ReferenceObservation>();
        if observation.observed_guard && !observation.referenced {
            effects
                .commands
                .entity(operation)
                .insert((custody::Inspected, Progress(Phase::CleanupRegistration)));
            continue;
        }
        let attempts = attempts.map_or(0, |attempts| attempts.0);
        if attempts >= 2 {
            effects.retain(
                operation,
                None,
                "checkout retained because native references could not be cleared".into(),
            );
            continue;
        }
        effects.commands.entity(operation).insert((
            ReferenceAttempts(attempts + 1),
            Progress(Phase::CleanupReferencePause),
        ));
        effects.pause_retry(operation);
    }
}

fn remove(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Destination,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        io::BlockingResultData<io::RunCommandOutcome>,
        io::BlockingResultFilter<io::RunCommandOutcome>,
    >,
    mut effects: Effects,
) {
    for (operation, repository, guard, destination, progress, job) in &operations {
        if progress.0 != Phase::CleanupRemove {
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(
                operation,
                io::RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "worktree".into(),
                        "remove".into(),
                        destination.0.to_string_lossy().into_owned(),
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
            (Some(io::RunCommandOutcome(Ok((_, _, true)))), _) => {
                effects.finish(operation, job.0, Phase::CleanupBranch)
            }
            (Some(io::RunCommandOutcome(Ok((_, error, _)))), _) => {
                effects.retain(operation, Some(job.0), error.trim().to_string())
            }
            (Some(io::RunCommandOutcome(Err(error))), _) => {
                effects.retain(operation, Some(job.0), error.0.clone())
            }
            (None, Some(failed)) => {
                effects.retain(operation, Some(job.0), failed.error.to_string())
            }
            (None, None) => {}
        }
    }
}

fn branch(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &RequestedBranch,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
        Option<&JournalPath>,
    )>,
    branches: Query<(), With<lease::DeleteBranch>>,
    completed: Query<
        io::BlockingResultData<io::RunCommandOutcome>,
        io::BlockingResultFilter<io::RunCommandOutcome>,
    >,
    mut effects: Effects,
) {
    for (operation, repository, guard, branch, checkout, progress, job, journal) in &operations {
        if progress.0 != Phase::CleanupBranch {
            continue;
        }
        let next = if journal.is_some() {
            Phase::CleanupJournal
        } else {
            Phase::Complete
        };
        if !branches.contains(checkout.0) {
            effects
                .commands
                .entity(checkout.0)
                .insert(lease::Lease(lease::Phase::Released))
                .remove::<(OperationTarget, lease::DirectoryGuard)>();
            effects
                .commands
                .entity(operation)
                .insert((CleanupFinished, Progress(next)));
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(
                operation,
                io::RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec!["branch".into(), "-d".into(), "--".into(), branch.0.clone()],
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
            (Some(io::RunCommandOutcome(Ok((_, _, true)))), _) => {
                effects
                    .commands
                    .entity(checkout.0)
                    .insert(lease::Lease(lease::Phase::Released))
                    .remove::<(OperationTarget, lease::DirectoryGuard)>();
                effects.commands.entity(operation).insert(CleanupFinished);
                effects.finish(operation, job.0, next);
            }
            (Some(io::RunCommandOutcome(Ok((_, error, _)))), _) => {
                effects.retain(operation, Some(job.0), error.trim().to_string())
            }
            (Some(io::RunCommandOutcome(Err(error))), _) => {
                effects.retain(operation, Some(job.0), error.0.clone())
            }
            (None, Some(failed)) => {
                effects.retain(operation, Some(job.0), failed.error.to_string())
            }
            (None, None) => {}
        }
    }
}

fn retain(
    operations: Query<(
        Entity,
        &Progress,
        &LeaseCheckout,
        &RetainedReason,
        Has<custody::Moved>,
        Has<custody::Returned>,
    )>,
    lease_owners: Query<&OperationTarget, With<lease::Checkout>>,
    mut effects: Effects,
) {
    for (operation, progress, checkout, reason, moved, returned) in &operations {
        if progress.0 != Phase::Retained {
            continue;
        }
        if moved && !returned {
            effects
                .commands
                .entity(operation)
                .insert(Progress(Phase::CleanupCustodyReturnCheck));
            continue;
        }
        if lease_owners
            .get(checkout.0)
            .is_ok_and(|owner| owner.entity() == operation)
        {
            effects
                .commands
                .entity(checkout.0)
                .insert(lease::Lease(lease::Phase::Retained))
                .remove::<(OperationTarget, lease::DirectoryGuard)>();
        }
        tracing::warn!(operation = ?operation, checkout = ?checkout.0, reason = %reason.0, "managed checkout retained after cleanup refusal");
        effects
            .commands
            .entity(operation)
            .insert((CleanupFinished, Progress(Phase::Complete)))
            .remove::<RepositoryGuard>();
    }
}
