use std::sync::Arc;

use crate::worktree::WorktreeCommand;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{
    AbortRequested, ActivationMetadata, ActivationSet, AddedCheckout, BaseRef, BlockingResultData,
    BlockingResultDataItem, BlockingResultFilter, Canonicalize, CanonicalizeOutcome,
    CheckoutPrepared, Destination, FailStep, Failure, FinishStep, Identify, IdentifyOutcome,
    Inspect, InspectOutcome, Job, LeaseCheckout, Phase, PreparedCheckout, Progress,
    RelativeDirectory, RepositoryGuard, RepositoryIdentity, RequestedBranch, Restored, RunCommand,
    RunCommandOutcome, SourceDirectory, StartIo, lease,
};
use crate::worktree::{TabWorktree, TabWorktreeActivation, TabWorktreeReady};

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
    completed: Query<BlockingResultData<IdentifyOutcome>, BlockingResultFilter<IdentifyOutcome>>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, repository, destination, _source, branch, base, progress, job, restored) in
        &operations
    {
        if progress.0 != Phase::Inspect {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, Identify(destination.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(IdentifyOutcome(Ok(checkout))), _)
                if checkout.common_dir == repository.0.common_dir
                    && (checkout.root == destination.0
                        || restored && destination.0.starts_with(&checkout.root)) =>
            {
                commands.entity(operation).insert((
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
                commands.queue(FinishStep(operation, job.0, next));
            }
            (Some(IdentifyOutcome(Ok(_))), _) => commands.queue(FailStep(
                operation,
                job.0,
                "managed worktree belongs to another repository".into(),
            )),
            (Some(IdentifyOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn verify_link(
    operations: Query<(Entity, &Destination, &Progress, Option<&Job>)>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, destination, progress, job) in &operations {
        if progress.0 != Phase::VerifyLink {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, Inspect(destination.0.join(".git"))));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(InspectOutcome(Ok(Some(metadata)))), _) if metadata.is_file() => {
                commands.queue(FinishStep(operation, job.0, Phase::VerifyCheckoutBranch));
            }
            (Some(InspectOutcome(Ok(_))), _) => commands.queue(FailStep(
                operation,
                job.0,
                "managed worktree directory is not a linked worktree".into(),
            )),
            (Some(InspectOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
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
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, destination, guard, expected, progress, job) in &operations {
        if progress.0 != Phase::VerifyCheckoutBranch {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(
                operation,
                RunCommand(WorktreeCommand {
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
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(RunCommandOutcome(Ok((branch, _, true)))), _) if branch.trim() == expected.0 => {
                commands.queue(FinishStep(operation, job.0, Phase::Execution));
            }
            (Some(RunCommandOutcome(Ok(_))), _) => commands.queue(FailStep(
                operation,
                job.0,
                format!("worktree is no longer on expected branch {}", expected.0),
            )),
            (Some(RunCommandOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.0.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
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
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    mut prepared: MessageWriter<CheckoutPrepared>,
    lease_owners: Query<&vmux_ecs::OperationTarget, With<lease::Checkout>>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, checkout, relative, source, metadata, progress, job, lease) in &operations {
        if progress.0 != Phase::Execution {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(
                operation,
                Canonicalize(checkout.0.root.join(&relative.0)),
            ));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        if stopped.contains(operation)
            || lease.is_some_and(|checkout| {
                !lease_owners
                    .get(checkout.0)
                    .is_ok_and(|owner| owner.entity() == operation)
            })
        {
            commands.queue(FinishStep(operation, job.0, Phase::Complete));
            continue;
        }
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) if path.starts_with(&checkout.0.root) => {
                let ready = match TabWorktreeReady::try_from((
                    path.as_path(),
                    source.0.to_string_lossy().as_ref(),
                    &metadata.0,
                    &checkout.0,
                )) {
                    Ok(ready) => ready,
                    Err(error) => {
                        commands.queue(FailStep(operation, job.0, error.to_string()));
                        continue;
                    }
                };
                commands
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
                    commands
                        .entity(checkout.0)
                        .insert(lease::Lease(lease::Phase::Prepared));
                }
                commands.queue(FinishStep(operation, job.0, Phase::Prepared));
                prepared.write(CheckoutPrepared { operation });
            }
            (Some(CanonicalizeOutcome(Ok(_))), _) => commands.queue(FailStep(
                operation,
                job.0,
                "project directory escapes worktree".into(),
            )),
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}
