use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{
    BlockingResultData, BlockingResultFilter, CleanupFinished, CleanupHold, Effects, Job,
    KeepCheckout, LeaseCheckout, Phase, Progress, RepositoryGuard, RepositoryIdentity,
    RetainedReason, io, lease,
};

mod finalize;
mod verify;

pub(super) struct CleanupPlugin;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct CleanupSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GuardSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct VerifySet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FinalizeSet;

impl Plugin for CleanupPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (GuardSet, VerifySet, FinalizeSet)
                .chain()
                .in_set(CleanupSet),
        )
        .add_systems(Update, (hold, lock).chain().in_set(GuardSet))
        .add_plugins((verify::VerifyPlugin, finalize::FinalizePlugin));
    }
}

fn hold(
    operations: Query<(Entity, &Progress, &CleanupHold)>,
    owners: Query<&vmux_ecs::OperationState>,
    mut effects: Effects,
) {
    for (operation, progress, hold) in &operations {
        if progress.0 != Phase::CleanupLock {
            continue;
        }
        if owners.get(hold.0).is_ok_and(|state| {
            matches!(
                state,
                vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
            )
        }) {
            continue;
        }
        effects.retain(
            operation,
            None,
            "checkout retained because its native cleanup hold ended without a release".into(),
        );
    }
}

fn lock(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &LeaseCheckout,
        &Progress,
        Option<&RepositoryGuard>,
        Option<&Job>,
        Has<KeepCheckout>,
        Option<&RetainedReason>,
        Has<CleanupHold>,
    )>,
    lease_owners: Query<&vmux_ecs::OperationTarget, With<lease::Checkout>>,
    completed: Query<
        BlockingResultData<io::AcquireOutcome>,
        BlockingResultFilter<io::AcquireOutcome>,
    >,
    durable: Query<(), With<lease::Durable>>,
    mut effects: Effects,
) {
    for (operation, repository, checkout, progress, guard, job, keep, retained, held) in &operations
    {
        if progress.0 != Phase::CleanupLock || held {
            continue;
        }
        if !lease_owners
            .get(checkout.0)
            .is_ok_and(|owner| owner.entity() == operation)
        {
            effects
                .commands
                .entity(operation)
                .insert((CleanupFinished, Progress(Phase::Complete)));
            continue;
        }
        if durable.contains(checkout.0) {
            effects.retain(
                operation,
                None,
                "checkout retained for its persisted workspace".into(),
            );
            continue;
        }
        if keep {
            let reason = retained.map_or_else(
                || "checkout retained by its current owner".to_string(),
                |retained| retained.0.clone(),
            );
            effects.retain(operation, None, reason);
            continue;
        }
        effects
            .commands
            .entity(checkout.0)
            .insert(lease::Lease(lease::Phase::Cleaning));
        if guard.is_some() && job.is_none() {
            effects
                .commands
                .entity(operation)
                .insert(Progress(Phase::CleanupRegistration));
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(operation, io::Acquire(repository.0.common_dir.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::AcquireOutcome(Ok(Some(guard)))), _) => {
                effects
                    .commands
                    .entity(operation)
                    .insert(RepositoryGuard(Arc::clone(guard)));
                effects.finish(operation, job.0, Phase::CleanupRegistration);
            }
            (Some(io::AcquireOutcome(Ok(None))), _) => {
                effects.finish(operation, job.0, Phase::CleanupLockPause);
                effects.pause_retry(operation);
            }
            (Some(io::AcquireOutcome(Err(error))), _) => {
                effects.retain(operation, Some(job.0), error.clone())
            }
            (None, Some(failed)) => {
                effects.retain(operation, Some(job.0), failed.error.to_string())
            }
            (None, None) => {}
        }
    }
}
