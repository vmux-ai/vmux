use std::sync::Arc;

use bevy::prelude::*;
use vmux_git::worktree::WorktreeCommand;
use vmux_job::JobResult;

use super::{
    ActivationMetadata, ActivationSet, AddedCheckout, BaseRef, Canonicalize, CheckoutPrepared,
    Destination, Effects, Identify, Inspect, Job, LeaseCheckout, Phase, PreparedCheckout, Progress,
    RelativeDirectory, RepositoryGuard, RepositoryIdentity, RequestedBranch, Restored,
    SourceDirectory, lease,
};
use crate::tab::TabWorktree;
use crate::worktree::{TabWorktreeActivation, TabWorktreeReady};

pub(super) struct ActivationPlugin;

impl Plugin for ActivationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (inspect, verify_link, verify_branch, execution)
                .chain()
                .in_set(ActivationSet),
        );
    }
}

fn inspect(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &Destination,
        &SourceDirectory,
        &RequestedBranch,
        &BaseRef,
        &Progress,
        Option<&Job>,
        Has<Restored>,
    )>,
    completed: Query<&JobResult<Identify>>,
    mut effects: Effects,
) {
    for (operation, repository, destination, _source, branch, base, progress, job, restored) in
        &operations
    {
        if progress.0 != Phase::Inspect {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(operation, Identify(destination.0.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok(checkout))
                if checkout.common_dir == repository.0.common_dir
                    && (checkout.root == destination.0
                        || restored && destination.0.starts_with(&checkout.root)) =>
            {
                effects.commands.entity(operation).insert((
                    Destination(checkout.root.clone()),
                    AddedCheckout(checkout.clone()),
                    ActivationMetadata(TabWorktree {
                        repo_root: repository.0.root.to_string_lossy().into_owned(),
                        checkout_dir: checkout.root.to_string_lossy().into_owned(),
                        branch: branch.0.clone(),
                        base_ref: base.0.clone(),
                    }),
                ));
                let next = if restored {
                    Phase::VerifyLink
                } else {
                    Phase::VerifyCheckoutBranch
                };
                effects.finish(operation, job.0, next);
            }
            Ok(Ok(_)) => effects.fail(
                operation,
                job.0,
                "managed worktree belongs to another repository".into(),
            ),
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn verify_link(
    operations: Query<(Entity, &Destination, &Progress, Option<&Job>)>,
    completed: Query<&JobResult<Inspect>>,
    mut effects: Effects,
) {
    for (operation, destination, progress, job) in &operations {
        if progress.0 != Phase::VerifyLink {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(operation, Inspect(destination.0.join(".git")));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok(Some(metadata))) if metadata.is_file() => {
                effects.finish(operation, job.0, Phase::VerifyCheckoutBranch)
            }
            Ok(Ok(_)) => effects.fail(
                operation,
                job.0,
                "managed worktree directory is not a linked worktree".into(),
            ),
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn verify_branch(
    operations: Query<(
        Entity,
        &Destination,
        &RepositoryGuard,
        &RequestedBranch,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<&JobResult<WorktreeCommand>>,
    mut effects: Effects,
) {
    for (operation, destination, guard, expected, progress, job) in &operations {
        if progress.0 != Phase::VerifyCheckoutBranch {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(
                operation,
                WorktreeCommand {
                    directory: destination.0.clone(),
                    arguments: vec![
                        "symbolic-ref".into(),
                        "--quiet".into(),
                        "--short".into(),
                        "HEAD".into(),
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
            Ok(Ok((branch, _, true))) if branch.trim() == expected.0 => {
                effects.finish(operation, job.0, Phase::Execution)
            }
            Ok(Ok(_)) => effects.fail(
                operation,
                job.0,
                format!("worktree is no longer on expected branch {}", expected.0),
            ),
            Ok(Err(error)) => effects.fail(operation, job.0, error.0.clone()),
            Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn execution(
    operations: Query<(
        Entity,
        &AddedCheckout,
        &RelativeDirectory,
        &SourceDirectory,
        &ActivationMetadata,
        &Progress,
        Option<&Job>,
        Option<&LeaseCheckout>,
    )>,
    completed: Query<&JobResult<Canonicalize>>,
    mut prepared: MessageWriter<CheckoutPrepared>,
    leases: lease::Leases,
    mut effects: Effects,
) {
    for (operation, checkout, relative, source, metadata, progress, job, lease) in &operations {
        if progress.0 != Phase::Execution {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(operation, Canonicalize(checkout.0.root.join(&relative.0)));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        if effects.stopped.contains(operation)
            || lease.is_some_and(|checkout| !leases.owns(checkout.0, operation))
        {
            effects.finish(operation, job.0, Phase::Complete);
            continue;
        }
        match &result.0 {
            Ok(Ok(path)) if path.starts_with(&checkout.0.root) => {
                let ready = match TabWorktreeReady::new(
                    path,
                    &source.0.to_string_lossy(),
                    &metadata.0,
                    &checkout.0,
                ) {
                    Ok(ready) => ready,
                    Err(error) => {
                        effects.fail(operation, job.0, error);
                        continue;
                    }
                };
                effects
                    .commands
                    .entity(operation)
                    .insert(PreparedCheckout {
                        activation: TabWorktreeActivation {
                            execution_dir: path.clone(),
                            metadata: metadata.0.clone(),
                            ready,
                        },
                    })
                    .remove::<RepositoryGuard>();
                if let Some(checkout) = lease {
                    effects
                        .commands
                        .entity(checkout.0)
                        .insert(lease::Lease(lease::Phase::Prepared));
                }
                effects.finish(operation, job.0, Phase::Prepared);
                prepared.write(CheckoutPrepared { operation });
            }
            Ok(Ok(_)) => effects.fail(
                operation,
                job.0,
                "project directory escapes worktree".into(),
            ),
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}
