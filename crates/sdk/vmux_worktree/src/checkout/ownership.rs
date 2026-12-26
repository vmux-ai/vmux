use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, OperationTarget};
use vmux_git::state::CheckedOutBranch;
use vmux_git::worktree::WorktreeCommand;

use super::{
    AbortRequested, BaseRef, BlockingResultData, BlockingResultFilter, BranchCreated,
    BranchSelected, CleanupFinished, CleanupHold, CreationRevision, Destination, Effects, Existing,
    Failure, Generated, IdentityObserved, Inspect, InspectOutcome, Job, JournalPath,
    JournalWritten, LeaseCheckout, MutationAttempted, MutationMade, OwnershipSet, Phase, Progress,
    RepositoryGuard, RepositoryIdentity, RequestedBranch, RestoreMissing, Restored, RunCommand,
    RunCommandOutcome, SourceRepository, lease,
};

pub(super) struct OwnershipPlugin;

impl Plugin for OwnershipPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (reserve, claim, adopt, resolve_base)
                .chain()
                .in_set(OwnershipSet),
        );
    }
}

fn reserve(
    operations: Query<(
        Entity,
        &Destination,
        &RequestedBranch,
        &SourceRepository,
        &Progress,
        Has<Existing>,
        Has<Restored>,
        Has<RestoreMissing>,
        Has<BranchSelected>,
    )>,
    leases: Query<lease::LeaseRow, With<lease::Checkout>>,
    mut effects: Effects,
) {
    for (
        operation,
        destination,
        branch,
        repository,
        progress,
        existing,
        restored,
        missing,
        selected,
    ) in &operations
    {
        if progress.0 != Phase::Claim || effects.stopped.contains(operation) {
            continue;
        }
        let checkout = match lease::LeaseLookup::from((&leases, destination.0.as_path())).0 {
            Some((checkout, lease::Phase::Released, _)) => checkout,
            Some((checkout, lease::Phase::Committed | lease::Phase::Retained, _))
                if !existing
                    && (restored && missing || selected)
                    && leases
                        .get(checkout)
                        .is_ok_and(|(_, _, seen, _, _)| seen.0 == branch.0) =>
            {
                checkout
            }
            None if !existing => effects
                .commands
                .spawn((
                    Name::new("Managed checkout"),
                    vmux_ecs::Active,
                    lease::Checkout,
                    ChildOf(repository.0),
                    Cwd(destination.0.clone()),
                    CheckedOutBranch(branch.0.clone()),
                    lease::Lease(lease::Phase::Reserved),
                ))
                .id(),
            _ => continue,
        };
        effects
            .commands
            .entity(checkout)
            .insert((
                OperationTarget::new(operation),
                lease::Lease(lease::Phase::Reserved),
                CheckedOutBranch(branch.0.clone()),
            ))
            .remove::<(
                lease::Identity,
                lease::InitialRevision,
                lease::DeleteBranch,
                lease::JournalPath,
            )>();
        if restored {
            effects.commands.entity(checkout).insert(lease::Durable);
        } else {
            effects.commands.entity(checkout).remove::<lease::Durable>();
        }
        effects
            .commands
            .entity(operation)
            .insert((LeaseCheckout(checkout), Progress(Phase::ResolveBase)));
    }
}

fn claim(
    operations: Query<(
        Entity,
        &Destination,
        &Progress,
        Has<Existing>,
        Has<Restored>,
    )>,
    leases: Query<lease::LeaseRow, With<lease::Checkout>>,
    holds: Query<(), With<CleanupHold>>,
    journals: Query<&lease::JournalPath, With<lease::Checkout>>,
    mut effects: Effects,
) {
    for (operation, destination, progress, existing, restored) in &operations {
        if progress.0 != Phase::Claim {
            continue;
        }
        if effects.stopped.contains(operation) {
            continue;
        }
        match lease::LeaseLookup::from((&leases, destination.0.as_path())).0 {
            Some((checkout, lease::Phase::Prepared, Some(owner))) if holds.contains(owner) => {
                effects
                    .commands
                    .entity(operation)
                    .insert((LeaseCheckout(checkout), Progress(Phase::Waiting)))
                    .remove::<RepositoryGuard>();
            }
            Some((checkout, lease::Phase::Prepared, _)) if existing => {
                if restored {
                    effects.commands.entity(checkout).insert(lease::Durable);
                }
                effects
                    .commands
                    .entity(checkout)
                    .insert((
                        OperationTarget::new(operation),
                        lease::Lease(lease::Phase::Reserved),
                    ))
                    .remove::<lease::DeleteBranch>();
                effects.commands.entity(operation).insert((
                    LeaseCheckout(checkout),
                    MutationAttempted,
                    MutationMade,
                    IdentityObserved,
                    Progress(Phase::Adopt),
                ));
                if let Ok(journal) = journals.get(checkout) {
                    effects
                        .commands
                        .entity(operation)
                        .insert((JournalPath(journal.0.clone()), JournalWritten));
                }
            }
            Some((checkout, lease::Phase::Prepared, _)) => {
                effects
                    .commands
                    .entity(operation)
                    .insert((LeaseCheckout(checkout), Progress(Phase::Waiting)))
                    .remove::<RepositoryGuard>();
            }
            Some((checkout, lease::Phase::Reserved | lease::Phase::Cleaning, owner))
                if owner != Some(operation) =>
            {
                effects
                    .commands
                    .entity(operation)
                    .insert((LeaseCheckout(checkout), Progress(Phase::Waiting)))
                    .remove::<RepositoryGuard>();
            }
            Some((_, lease::Phase::Committed | lease::Phase::Retained, _)) if existing => {
                effects
                    .commands
                    .entity(operation)
                    .insert(Progress(Phase::Inspect));
            }
            Some((checkout, _, owner)) if owner == Some(operation) => {
                effects
                    .commands
                    .entity(operation)
                    .insert((LeaseCheckout(checkout), Progress(Phase::ResolveBase)));
            }
            None if existing => {
                effects
                    .commands
                    .entity(operation)
                    .insert(Progress(Phase::Inspect));
            }
            _ => {
                effects.commands.entity(operation).insert((
                    Failure("managed checkout ownership is unavailable".into()),
                    Progress(Phase::Complete),
                ));
            }
        }
    }
}

fn adopt(
    operations: Query<(
        Entity,
        &LeaseCheckout,
        &Destination,
        &Progress,
        Option<&Job>,
    )>,
    identities: Query<&lease::Identity>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    lease_owners: Query<&OperationTarget, With<lease::Checkout>>,
    mut effects: Effects,
) {
    for (operation, checkout, destination, progress, job) in &operations {
        if progress.0 != Phase::Adopt {
            continue;
        }
        if !lease_owners
            .get(checkout.0)
            .is_ok_and(|owner| owner.entity() == operation)
        {
            effects.commands.entity(operation).insert((
                AbortRequested,
                CleanupFinished,
                Progress(Phase::Complete),
            ));
            continue;
        }
        let Ok(identity) = identities.get(checkout.0) else {
            effects.retain(
                operation,
                job.map(|job| job.0),
                "adopted checkout has no verified identity".into(),
            );
            continue;
        };
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request_io(operation, Inspect(destination.0.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(InspectOutcome(Ok(Some(metadata)))), _)
                if lease::IdentityOps(*identity).matches(metadata) =>
            {
                effects.finish(operation, job.0, Phase::Evidence)
            }
            (Some(InspectOutcome(Ok(_))), _) => effects.retain(
                operation,
                Some(job.0),
                "checkout identity changed before adoption".into(),
            ),
            (Some(InspectOutcome(Err(error))), _) => {
                effects.retain(operation, Some(job.0), error.clone())
            }
            (None, Some(failed)) => {
                effects.retain(operation, Some(job.0), failed.error.to_string())
            }
            (None, None) => {}
        }
    }
}

fn resolve_base(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &BaseRef,
        &RequestedBranch,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
        Has<Generated>,
        Has<BranchCreated>,
    )>,
    completed: Query<
        BlockingResultData<RunCommandOutcome>,
        BlockingResultFilter<RunCommandOutcome>,
    >,
    mut effects: Effects,
) {
    for (operation, repository, guard, base, branch, checkout, progress, job, generated, created) in
        &operations
    {
        if progress.0 != Phase::ResolveBase {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let reference = if generated || created {
                &base.0
            } else {
                &branch.0
            };
            let task = effects.request_io(
                operation,
                RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "rev-parse".into(),
                        "--verify".into(),
                        format!("{reference}^{{commit}}"),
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
            (Some(RunCommandOutcome(Ok((revision, _, true)))), _) => {
                let revision = revision.trim().to_string();
                effects
                    .commands
                    .entity(checkout.0)
                    .insert(lease::InitialRevision(revision.clone()));
                if generated || created {
                    effects
                        .commands
                        .entity(checkout.0)
                        .insert(lease::DeleteBranch);
                }
                effects
                    .commands
                    .entity(operation)
                    .insert(CreationRevision(revision));
                effects.finish(operation, job.0, Phase::JournalDirectory);
            }
            (Some(RunCommandOutcome(Ok((_, error, _)))), _) => {
                effects.fail(operation, job.0, error.trim().to_string())
            }
            (Some(RunCommandOutcome(Err(error))), _) => {
                effects.fail(operation, job.0, error.0.clone())
            }
            (None, Some(failed)) => effects.fail(operation, job.0, failed.error.to_string()),
            (None, None) => {}
        }
    }
}
