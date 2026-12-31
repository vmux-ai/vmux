use crate::state::CheckedOutBranch;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::Cwd;

use super::{
    AbortRequested, BlockingResultData, BlockingResultDataItem, BlockingResultFilter,
    BranchCreated, Canonicalize, CanonicalizeOutcome, Destination, Existing, FailStep, Failure,
    FinishStep, Generated, Inspect, InspectOutcome, Job, LocalBranch, PathAttempt, Phase, Progress,
    PrunedRegistration, RecoveryRegistration, Registration, RequestedBranch, RestoreMissing,
    Restored, StartIo, StorageDirectory, TargetPathSet, io, lease,
};
use crate::worktree::WorktreeName;

pub(super) struct TargetPathPlugin;

impl Plugin for TargetPathPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                choose_path,
                inspect_destination,
                canonical_destination,
                normalize_recovery,
            )
                .chain()
                .in_set(TargetPathSet),
        );
    }
}

fn choose_path(
    operations: Query<(
        Entity,
        &StorageDirectory,
        &Progress,
        &PathAttempt,
        Option<&WorktreeName>,
        Option<&RequestedBranch>,
        Has<Generated>,
    )>,
    registrations: Query<(&Cwd, &ChildOf), With<Registration>>,
    branches: Query<(&CheckedOutBranch, &ChildOf), With<LocalBranch>>,
    leases: Query<lease::LeaseRow, With<lease::Checkout>>,
    mut commands: Commands,
) {
    for (operation, storage, progress, attempt, hint, branch, generated) in &operations {
        if progress.0 != Phase::ChoosePath {
            continue;
        }
        let base = match (hint, branch) {
            (Some(hint), _) => WorktreeName::from(hint.0.as_str()).0,
            (_, Some(branch)) => {
                WorktreeName::from(branch.0.strip_prefix("vmux/").unwrap_or(&branch.0)).0
            }
            _ => "task".into(),
        };
        if !generated && branch.is_none() {
            continue;
        }
        let mut candidate = attempt.0;
        let (path, branch) = loop {
            let slug = if candidate == 1 {
                base.clone()
            } else {
                format!("{base}-{}", candidate)
            };
            let path = storage.0.join(&slug);
            let branch = if generated {
                format!("vmux/{slug}")
            } else {
                branch.map(|branch| branch.0.clone()).unwrap_or_default()
            };
            let collision = registrations
                .iter()
                .any(|(seen, parent)| parent.parent() == operation && seen.0 == path)
                || generated
                    && branches
                        .iter()
                        .any(|(seen, parent)| parent.parent() == operation && seen.0 == branch);
            let retained_path = generated
                && lease::LeaseLookup::from((&leases, path.as_path()))
                    .0
                    .is_some_and(|(_, phase, _)| phase != lease::Phase::Released);
            if collision || retained_path {
                candidate += 1;
                continue;
            }
            break (path, branch);
        };
        commands.entity(operation).insert((
            PathAttempt(candidate),
            Destination(path),
            RequestedBranch(branch),
            Progress(Phase::InspectDestination),
        ));
    }
}

fn inspect_destination(
    operations: Query<(
        Entity,
        &Destination,
        &Progress,
        Option<&Job>,
        Option<&PathAttempt>,
        Has<Existing>,
        Has<Restored>,
        Has<BranchCreated>,
        Has<PrunedRegistration>,
    )>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, destination, progress, job, attempt, existing, restored, created, pruned) in
        &operations
    {
        if progress.0 != Phase::InspectDestination {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, Inspect(destination.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(InspectOutcome(Ok(Some(metadata)))), _)
                if (metadata.is_dir() || metadata.is_symlink()) && (existing || restored) =>
            {
                commands.entity(operation).insert(Existing);
                commands.queue(FinishStep(operation, job.0, Phase::CanonicalDestination));
            }
            (Some(InspectOutcome(Ok(Some(_)))), _) if !existing && !restored && !created => {
                let next = attempt.map_or(1, |attempt| attempt.0 + 1);
                commands.entity(operation).insert(PathAttempt(next));
                commands.queue(FinishStep(operation, job.0, Phase::ChoosePath));
            }
            (Some(InspectOutcome(Ok(Some(_)))), _) => commands.queue(FailStep(
                operation,
                job.0,
                "worktree destination already exists or is not a directory".into(),
            )),
            (Some(InspectOutcome(Ok(None))), _) if existing && !pruned => {
                commands.queue(FinishStep(operation, job.0, Phase::PruneRegistration));
            }
            (Some(InspectOutcome(Ok(None))), _) if existing => commands.queue(FailStep(
                operation,
                job.0,
                "branch is registered to a missing worktree".into(),
            )),
            (Some(InspectOutcome(Ok(None))), _) if restored => {
                commands.entity(operation).insert(RestoreMissing);
                commands.queue(FinishStep(operation, job.0, Phase::Storage));
            }
            (Some(InspectOutcome(Ok(None))), _) => {
                commands.queue(FinishStep(operation, job.0, Phase::Claim));
            }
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

fn canonical_destination(
    operations: Query<(Entity, &Destination, &Progress, Option<&Job>)>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, destination, progress, job) in &operations {
        if progress.0 != Phase::CanonicalDestination {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            commands.queue(StartIo(operation, Canonicalize(destination.0.clone())));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                commands.entity(operation).insert(Destination(path.clone()));
                commands.queue(FinishStep(operation, job.0, Phase::Claim));
            }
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

fn normalize_recovery(
    operations: Query<(
        Entity,
        &Destination,
        &StorageDirectory,
        &RequestedBranch,
        &Progress,
        Option<&Job>,
        Has<PrunedRegistration>,
        Option<&RecoveryRegistration>,
    )>,
    registrations: Query<(&Cwd, Option<&CheckedOutBranch>, &ChildOf), With<Registration>>,
    completed: Query<
        BlockingResultData<io::CanonicalParentOutcome>,
        BlockingResultFilter<io::CanonicalParentOutcome>,
    >,
    stopped: Query<(), Or<(With<AbortRequested>, With<Failure>)>>,
    mut commands: Commands,
) {
    for (operation, destination, storage, expected, progress, job, pruned, authorized) in
        &operations
    {
        if progress.0 != Phase::NormalizeRecovery {
            continue;
        }
        let Some(job) = job else {
            if stopped.contains(operation) {
                continue;
            }
            if !destination.0.is_absolute() {
                commands.entity(operation).insert((
                    Failure("managed worktree path must be absolute".into()),
                    Progress(Phase::Complete),
                ));
                continue;
            }
            commands.queue(StartIo(
                operation,
                io::CanonicalParent(destination.0.clone()),
            ));
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        let path = match (outcome, failed) {
            (Some(io::CanonicalParentOutcome(Ok(path))), _) => path,
            (Some(io::CanonicalParentOutcome(Err(error))), _) => {
                commands.queue(FailStep(operation, job.0, error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands.queue(FailStep(operation, job.0, failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        let registration = registrations.iter().find(|(path_seen, branch, parent)| {
            parent.parent() == operation
                && (path_seen.0 == *path || branch.is_some_and(|branch| branch.0 == expected.0))
        });
        match registration {
            Some((seen, Some(branch), _))
                if seen.0 == *path && branch.0 == expected.0 && !pruned =>
            {
                commands.entity(operation).insert((
                    Destination(path.clone()),
                    RecoveryRegistration(path.clone()),
                ));
                commands.queue(FinishStep(operation, job.0, Phase::PruneRegistration));
            }
            Some(_) => commands.queue(FailStep(
                operation,
                job.0,
                "worktree registration does not allow recovery at this path".into(),
            )),
            None if path.parent() == Some(storage.0.as_path())
                || authorized.is_some_and(|authorized| authorized.0 == *path) =>
            {
                commands.entity(operation).insert(Destination(path.clone()));
                commands.queue(FinishStep(operation, job.0, Phase::Claim));
            }
            None => commands.queue(FailStep(
                operation,
                job.0,
                "managed worktree path escapes its repository storage directory".into(),
            )),
        }
    }
}
