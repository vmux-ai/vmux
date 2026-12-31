use std::iter;
use std::path::PathBuf;
use std::sync::Arc;

use crate::worktree::WorktreeCommand;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::super::{
    Destination, FinishStep, Job, LeaseCheckout, Phase, Progress, RepositoryGuard,
    RepositoryIdentity, RequestedBranch, RetainStep, StartIo, custody, io, lease,
};
use super::VerifySet;

pub(super) struct VerifyPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum VerifyPhase {
    Identity,
    GitState,
}

impl Plugin for VerifyPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (VerifyPhase::Identity, VerifyPhase::GitState)
                .chain()
                .in_set(VerifySet),
        )
        .add_systems(
            Update,
            (registration, identity)
                .chain()
                .in_set(VerifyPhase::Identity),
        )
        .add_systems(
            Update,
            (head, revision, status)
                .chain()
                .in_set(VerifyPhase::GitState),
        );
    }
}

fn registration(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Destination,
        &RequestedBranch,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        io::BlockingResultData<io::RunCommandOutcome>,
        io::BlockingResultFilter<io::RunCommandOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, repository, guard, destination, expected, progress, job) in &operations {
        if progress.0 != Phase::CleanupRegistration {
            continue;
        }
        let Some(job) = job else {
            commands.queue(StartIo(
                operation,
                io::RunCommand(WorktreeCommand {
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
        let Ok(io::BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::RunCommandOutcome(Ok((output, _, true)))), _) => {
                let mut path = None;
                let mut branch = None;
                let mut matching = false;
                for field in output.split('\0').chain(iter::once("")) {
                    if field.is_empty() {
                        if path.as_deref() == Some(destination.0.as_path())
                            && branch == Some(expected.0.as_str())
                        {
                            matching = true;
                        }
                        path = None;
                        branch = None;
                    } else if let Some(value) = field.strip_prefix("worktree ") {
                        path = Some(PathBuf::from(value));
                    } else if let Some(value) = field.strip_prefix("branch refs/heads/") {
                        branch = Some(value);
                    }
                }
                if matching {
                    commands.queue(FinishStep(operation, job.0, Phase::CleanupIdentity));
                } else {
                    commands.queue(RetainStep(
                        operation,
                        Some(job.0),
                        "worktree registration changed before cleanup".into(),
                    ));
                }
            }
            (Some(io::RunCommandOutcome(Ok((_, error, _)))), _) => {
                commands.queue(RetainStep(operation, Some(job.0), error.trim().to_string()));
            }
            (Some(io::RunCommandOutcome(Err(error))), _) => {
                commands.queue(RetainStep(operation, Some(job.0), error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(RetainStep(operation, Some(job.0), failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn identity(
    operations: Query<(
        Entity,
        &Destination,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
    )>,
    identities: Query<(&lease::Identity, Has<lease::DirectoryGuard>)>,
    completed: Query<
        io::BlockingResultData<io::InspectOutcome>,
        io::BlockingResultFilter<io::InspectOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, destination, checkout, progress, job) in &operations {
        if progress.0 != Phase::CleanupIdentity {
            continue;
        }
        let Ok((identity, true)) = identities.get(checkout.0) else {
            commands.queue(RetainStep(
                operation,
                None,
                "checkout has no verified creation identity".into(),
            ));
            continue;
        };
        let Some(job) = job else {
            commands.queue(StartIo(operation, io::Inspect(destination.0.clone())));
            continue;
        };
        let Ok(io::BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::InspectOutcome(Ok(Some(metadata)))), _) if *identity == *metadata => {
                commands.queue(FinishStep(operation, job.0, Phase::CleanupHead));
            }
            (Some(io::InspectOutcome(Ok(_))), _) => commands.queue(RetainStep(
                operation,
                Some(job.0),
                "checkout directory changed before cleanup".into(),
            )),
            (Some(io::InspectOutcome(Err(error))), _) => {
                commands.queue(RetainStep(operation, Some(job.0), error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(RetainStep(operation, Some(job.0), failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn head(
    operations: Query<(
        Entity,
        &Destination,
        &RepositoryGuard,
        &RequestedBranch,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        io::BlockingResultData<io::RunCommandOutcome>,
        io::BlockingResultFilter<io::RunCommandOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, destination, guard, expected, progress, job) in &operations {
        if progress.0 != Phase::CleanupHead {
            continue;
        }
        let Some(job) = job else {
            commands.queue(StartIo(
                operation,
                io::RunCommand(WorktreeCommand {
                    directory: destination.0.clone(),
                    arguments: vec![
                        "symbolic-ref".into(),
                        "--quiet".into(),
                        "--short".into(),
                        "HEAD".into(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            ));
            continue;
        };
        let Ok(io::BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::RunCommandOutcome(Ok((current, _, true)))), _)
                if current.trim() == expected.0 =>
            {
                commands.queue(FinishStep(operation, job.0, Phase::CleanupRevision));
            }
            (Some(io::RunCommandOutcome(Ok(_))), _) => commands.queue(RetainStep(
                operation,
                Some(job.0),
                "worktree HEAD changed before cleanup".into(),
            )),
            (Some(io::RunCommandOutcome(Err(error))), _) => {
                commands.queue(RetainStep(operation, Some(job.0), error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(RetainStep(operation, Some(job.0), failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn revision(
    operations: Query<(
        Entity,
        &Destination,
        &RepositoryGuard,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
    )>,
    revisions: Query<&lease::InitialRevision>,
    completed: Query<
        io::BlockingResultData<io::RunCommandOutcome>,
        io::BlockingResultFilter<io::RunCommandOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, destination, guard, checkout, progress, job) in &operations {
        if progress.0 != Phase::CleanupRevision {
            continue;
        }
        let Ok(expected) = revisions.get(checkout.0) else {
            commands.queue(RetainStep(
                operation,
                None,
                "checkout has no verified creation revision".into(),
            ));
            continue;
        };
        let Some(job) = job else {
            commands.queue(StartIo(
                operation,
                io::RunCommand(WorktreeCommand {
                    directory: destination.0.clone(),
                    arguments: vec!["rev-parse".into(), "--verify".into(), "HEAD".into()],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            ));
            continue;
        };
        let Ok(io::BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::RunCommandOutcome(Ok((current, _, true)))), _)
                if current.trim() == expected.0 =>
            {
                commands.queue(FinishStep(operation, job.0, Phase::CleanupStatus));
            }
            (Some(io::RunCommandOutcome(Ok(_))), _) => commands.queue(RetainStep(
                operation,
                Some(job.0),
                "worktree revision changed before cleanup".into(),
            )),
            (Some(io::RunCommandOutcome(Err(error))), _) => {
                commands.queue(RetainStep(operation, Some(job.0), error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(RetainStep(operation, Some(job.0), failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn status(
    operations: Query<(
        Entity,
        &Destination,
        &RepositoryGuard,
        &Progress,
        Option<&Job>,
        Has<custody::Moved>,
        Has<custody::Inspected>,
    )>,
    completed: Query<
        io::BlockingResultData<io::RunCommandOutcome>,
        io::BlockingResultFilter<io::RunCommandOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, destination, guard, progress, job, moved, inspected) in &operations {
        if progress.0 != Phase::CleanupStatus {
            continue;
        }
        let Some(job) = job else {
            commands.queue(StartIo(
                operation,
                io::RunCommand(WorktreeCommand {
                    directory: destination.0.clone(),
                    arguments: vec![
                        "status".into(),
                        "--porcelain=v1".into(),
                        "--untracked-files=all".into(),
                        "--ignored=matching".into(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            ));
            continue;
        };
        let Ok(io::BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::RunCommandOutcome(Ok((output, _, true)))), _) if output.trim().is_empty() => {
                let next = if inspected {
                    Phase::CleanupRemove
                } else if moved {
                    Phase::CleanupReferences
                } else {
                    Phase::CleanupCustodyPlan
                };
                commands.queue(FinishStep(operation, job.0, next));
            }
            (Some(io::RunCommandOutcome(Ok((_, error, true)))), _) => commands.queue(RetainStep(
                operation,
                Some(job.0),
                format!("checkout contains local files and was retained: {error}"),
            )),
            (Some(io::RunCommandOutcome(Ok((_, error, _)))), _) => {
                commands.queue(RetainStep(operation, Some(job.0), error.trim().to_string()));
            }
            (Some(io::RunCommandOutcome(Err(error))), _) => {
                commands.queue(RetainStep(operation, Some(job.0), error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(RetainStep(operation, Some(job.0), failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}
