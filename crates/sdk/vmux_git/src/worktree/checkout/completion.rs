use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationState, OperationTarget, OperationTargetRevision};

use super::{
    AbortRequested, CheckoutFailed, CheckoutTargetRevision, CleanupFinished, CommitCheckout,
    CommitSet, Committed, FailStep, Failure, FinishStep, IdentityObserved, Job, JournalPath,
    JournalWritten, LeaseCheckout, MutationAttempted, MutationMade, Phase, PreparedCheckout,
    Progress, RepositoryGuard, RetainedReason, RetryDeadline, RetryReady, SourceRepository,
    StartIo, custody, io, lease,
};
use crate::worktree::{CheckoutWorkDirectory, TabWorktree};

pub(super) struct CompletionPlugin;

impl Plugin for CompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (commit, abort, cleanup_journal).chain().in_set(CommitSet),
        )
        .add_systems(Update, finish_operations.after(custody::CustodySet))
        .add_systems(
            Update,
            (retire_released, retire_repositories)
                .chain()
                .after(finish_operations),
        );
    }
}

fn commit(
    mut requests: MessageReader<CommitCheckout>,
    operations: Query<
        (
            &OperationTarget,
            &OperationTargetRevision,
            &Progress,
            &PreparedCheckout,
            Option<&LeaseCheckout>,
            Option<&JournalPath>,
        ),
        (Without<AbortRequested>, Without<Failure>),
    >,
    targets: Query<(
        &CheckoutTargetRevision,
        Option<&TabWorktree>,
        Option<&CheckoutWorkDirectory>,
    )>,
    lease_owners: Query<&OperationTarget, With<lease::Checkout>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((target, revision, progress, prepared, checkout, journal)) =
            operations.get(request.operation)
        else {
            continue;
        };
        if target.entity() != request.target
            || revision.0 != request.revision
            || progress.0 != Phase::Prepared
        {
            continue;
        }
        let Ok((current, worktree, directory)) = targets.get(request.target) else {
            continue;
        };
        if current.0 != request.revision {
            continue;
        }
        let activation = &prepared.activation;
        let applied = match worktree {
            Some(worktree) => {
                worktree.checkout_dir == activation.metadata.checkout_dir
                    && worktree.branch == activation.metadata.branch
            }
            None => directory
                .is_some_and(|directory| directory.0 == activation.execution_dir.to_string_lossy()),
        };
        if !applied
            || checkout.is_some_and(|checkout| {
                !lease_owners
                    .get(checkout.0)
                    .is_ok_and(|owner| owner.entity() == request.operation)
            })
        {
            continue;
        }
        if let Some(checkout) = checkout {
            commands
                .entity(checkout.0)
                .insert(lease::Lease(lease::Phase::Committed))
                .remove::<(OperationTarget, lease::DirectoryGuard)>();
        }
        let next = if journal.is_some() {
            Phase::CleanupJournal
        } else {
            Phase::Complete
        };
        commands
            .entity(request.operation)
            .insert((Committed, Progress(next)));
    }
}

fn abort(
    operations: Query<
        (
            Entity,
            &Progress,
            Option<&Job>,
            Has<MutationAttempted>,
            Has<IdentityObserved>,
        ),
        Or<(With<AbortRequested>, With<Failure>)>,
    >,
    mut commands: Commands,
) {
    for (operation, progress, job, attempted, observed) in &operations {
        if job.is_some()
            || matches!(
                progress.0,
                Phase::CleanupLock
                    | Phase::CleanupLockPause
                    | Phase::CleanupRegistration
                    | Phase::CleanupIdentity
                    | Phase::CleanupHead
                    | Phase::CleanupRevision
                    | Phase::CleanupStatus
                    | Phase::CleanupCustodyPlan
                    | Phase::CleanupCustodyJournal
                    | Phase::CleanupCustodyMove
                    | Phase::CleanupCustodyInspect
                    | Phase::CleanupCustodyRecord
                    | Phase::CleanupCustodyReturnCheck
                    | Phase::CleanupCustodyReturnPlan
                    | Phase::CleanupCustodyReturn
                    | Phase::CleanupReferences
                    | Phase::CleanupReferenceReview
                    | Phase::CleanupReferencePause
                    | Phase::CleanupRemove
                    | Phase::CleanupBranch
                    | Phase::CleanupJournal
                    | Phase::Retained
                    | Phase::Complete
                    | Phase::Evidence
            )
        {
            continue;
        }
        let next = if attempted && !observed {
            Phase::ObserveIdentity
        } else {
            Phase::Complete
        };
        commands
            .entity(operation)
            .insert(Progress(next))
            .remove::<PreparedCheckout>();
    }
}

fn cleanup_journal(
    operations: Query<(Entity, &JournalPath, &Progress, Option<&Job>)>,
    completed: Query<
        io::BlockingResultData<io::RemoveJournalOutcome>,
        io::BlockingResultFilter<io::RemoveJournalOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, path, progress, job) in &operations {
        if progress.0 != Phase::CleanupJournal {
            continue;
        }
        let Some(job) = job else {
            commands.queue(StartIo(operation, io::RemoveJournal(path.0.clone())));
            continue;
        };
        let Ok(io::BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::RemoveJournalOutcome(Ok(()))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::Complete));
            }
            (Some(io::RemoveJournalOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}

fn finish_operations(
    operations: Query<(
        Entity,
        &Progress,
        Option<&Failure>,
        Has<AbortRequested>,
        Has<Committed>,
        Has<MutationMade>,
        Has<MutationAttempted>,
        Has<CleanupFinished>,
        Has<IdentityObserved>,
        Has<JournalWritten>,
        Option<&LeaseCheckout>,
        Option<&RetainedReason>,
    )>,
    mut failures: MessageWriter<CheckoutFailed>,
    lease_owners: Query<&OperationTarget, With<lease::Checkout>>,
    mut commands: Commands,
) {
    for (
        operation,
        progress,
        error,
        abort,
        committed,
        made,
        attempted,
        cleaned,
        observed,
        journal,
        checkout,
        retained,
    ) in &operations
    {
        if progress.0 != Phase::Complete {
            continue;
        }
        if (made || attempted) && !committed && !cleaned {
            let next = if !observed {
                Phase::ObserveIdentity
            } else {
                Phase::CleanupLock
            };
            commands.entity(operation).insert(Progress(next));
            continue;
        }
        if !attempted && !committed && !cleaned {
            if let Some(checkout) = checkout
                && lease_owners
                    .get(checkout.0)
                    .is_ok_and(|owner| owner.entity() == operation)
            {
                commands
                    .entity(checkout.0)
                    .insert(lease::Lease(lease::Phase::Released))
                    .remove::<(OperationTarget, lease::DirectoryGuard)>();
            }
            if journal {
                commands
                    .entity(operation)
                    .insert((CleanupFinished, Progress(Phase::CleanupJournal)));
                continue;
            }
        }
        let state = if abort {
            OperationState::Canceled
        } else if error.is_some() || retained.is_some() {
            OperationState::Failed
        } else {
            OperationState::Succeeded
        };
        if let Some(error) = error {
            failures.write(CheckoutFailed {
                operation,
                error: error.0.clone(),
            });
        } else if let Some(reason) = retained {
            failures.write(CheckoutFailed {
                operation,
                error: reason.0.clone(),
            });
        }
        commands.entity(operation).insert(state).remove::<(
            Progress,
            RepositoryGuard,
            Job,
            RetryDeadline,
            RetryReady,
        )>();
    }
}

fn retire_released(
    checkouts: Query<(Entity, &lease::Lease), With<lease::Checkout>>,
    mut commands: Commands,
) {
    for (entity, lease) in &checkouts {
        if lease.0 == lease::Phase::Released {
            commands.entity(entity).try_despawn();
        }
    }
}

fn retire_repositories(
    repositories: Query<(Entity, Option<&Children>), With<lease::Repository>>,
    operations: Query<(&SourceRepository, &OperationState)>,
    mut commands: Commands,
) {
    for (entity, children) in &repositories {
        if children.is_some_and(|children| !children.is_empty()) {
            continue;
        }
        if operations.iter().any(|(repository, state)| {
            repository.0 == entity
                && matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            continue;
        }
        commands.entity(entity).try_despawn();
    }
}
