use bevy::prelude::*;
use vmux_ecs::Cwd;
use vmux_git::state::CheckedOutBranch;
use vmux_job::JobResult;

use super::{
    BranchCreated, Canonicalize, Destination, Effects, Existing, Failure, Generated, Inspect, Job,
    LocalBranch, PathAttempt, Phase, Progress, PrunedRegistration, RecoveryRegistration,
    Registration, RequestedBranch, RestoreMissing, Restored, StorageDirectory, TargetPathSet,
    lease,
};
use crate::driver;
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
    leases: lease::Leases,
    mut effects: Effects,
) {
    for (operation, storage, progress, attempt, hint, branch, generated) in &operations {
        if progress.0 != Phase::ChoosePath {
            continue;
        }
        let base = match (hint, branch) {
            (Some(hint), _) => crate::worktree::WorktreeNameOps::sanitize(&hint.0),
            (_, Some(branch)) => crate::worktree::WorktreeNameOps::sanitize(
                branch.0.strip_prefix("vmux/").unwrap_or(&branch.0),
            ),
            _ => "task".into(),
        };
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
                branch.unwrap().0.clone()
            };
            let collision = registrations
                .iter()
                .any(|(seen, parent)| parent.parent() == operation && seen.0 == path)
                || generated
                    && branches
                        .iter()
                        .any(|(seen, parent)| parent.parent() == operation && seen.0 == branch);
            let retained_path = generated
                && leases
                    .find(&path)
                    .is_some_and(|(_, phase, _)| phase != lease::Phase::Released);
            if collision || retained_path {
                candidate += 1;
                continue;
            }
            break (path, branch);
        };
        effects.commands.entity(operation).insert((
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
    completed: Query<&JobResult<Inspect>>,
    mut effects: Effects,
) {
    for (operation, destination, progress, job, attempt, existing, restored, created, pruned) in
        &operations
    {
        if progress.0 != Phase::InspectDestination {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(operation, Inspect(destination.0.clone()));
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        match &result.0 {
            Ok(Ok(Some(metadata)))
                if (metadata.is_dir() || metadata.is_symlink()) && (existing || restored) =>
            {
                effects.commands.entity(operation).insert(Existing);
                effects.finish(operation, job.0, Phase::CanonicalDestination);
            }
            Ok(Ok(Some(_))) if !existing && !restored && !created => {
                effects
                    .commands
                    .entity(operation)
                    .insert(PathAttempt(attempt.unwrap().0 + 1));
                effects.finish(operation, job.0, Phase::ChoosePath);
            }
            Ok(Ok(Some(_))) => effects.fail(
                operation,
                job.0,
                "worktree destination already exists or is not a directory".into(),
            ),
            Ok(Ok(None)) if existing && !pruned => {
                effects.finish(operation, job.0, Phase::PruneRegistration)
            }
            Ok(Ok(None)) if existing => effects.fail(
                operation,
                job.0,
                "branch is registered to a missing worktree".into(),
            ),
            Ok(Ok(None)) if restored => {
                effects.commands.entity(operation).insert(RestoreMissing);
                effects.finish(operation, job.0, Phase::Storage);
            }
            Ok(Ok(None)) => effects.finish(operation, job.0, Phase::Claim),
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
        }
    }
}

fn canonical_destination(
    operations: Query<(Entity, &Destination, &Progress, Option<&Job>)>,
    completed: Query<&JobResult<Canonicalize>>,
    mut effects: Effects,
) {
    for (operation, destination, progress, job) in &operations {
        if progress.0 != Phase::CanonicalDestination {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            let task = effects.request(operation, Canonicalize(destination.0.clone()));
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
                    .insert(Destination(path.clone()));
                effects.finish(operation, job.0, Phase::Claim);
            }
            Ok(Err(error)) | Err(error) => effects.fail(operation, job.0, error.clone()),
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
    completed: Query<&JobResult<driver::checkout::CanonicalParent>>,
    mut effects: Effects,
) {
    for (operation, destination, storage, expected, progress, job, pruned, authorized) in
        &operations
    {
        if progress.0 != Phase::NormalizeRecovery {
            continue;
        }
        let Some(job) = job else {
            if effects.stopped.contains(operation) {
                continue;
            }
            if !destination.0.is_absolute() {
                effects.commands.entity(operation).insert((
                    Failure("managed worktree path must be absolute".into()),
                    Progress(Phase::Complete),
                ));
                continue;
            }
            let task = effects.request(
                operation,
                driver::checkout::CanonicalParent(destination.0.clone()),
            );
            effects.commands.entity(operation).insert(Job(task));
            continue;
        };
        let Ok(result) = completed.get(job.0) else {
            continue;
        };
        let path = match &result.0 {
            Ok(Ok(path)) => path,
            Ok(Err(error)) | Err(error) => {
                effects.fail(operation, job.0, error.clone());
                continue;
            }
        };
        let registration = registrations.iter().find(|(path_seen, branch, parent)| {
            parent.parent() == operation
                && (path_seen.0 == *path || branch.is_some_and(|branch| branch.0 == expected.0))
        });
        match registration {
            Some((seen, Some(branch), _))
                if seen.0 == *path && branch.0 == expected.0 && !pruned =>
            {
                effects.commands.entity(operation).insert((
                    Destination(path.clone()),
                    RecoveryRegistration(path.clone()),
                ));
                effects.finish(operation, job.0, Phase::PruneRegistration);
            }
            Some(_) => effects.fail(
                operation,
                job.0,
                "worktree registration does not allow recovery at this path".into(),
            ),
            None if path.parent() == Some(storage.0.as_path())
                || authorized.is_some_and(|authorized| authorized.0 == *path) =>
            {
                effects
                    .commands
                    .entity(operation)
                    .insert(Destination(path.clone()));
                effects.finish(operation, job.0, Phase::Claim);
            }
            None => effects.fail(
                operation,
                job.0,
                "managed worktree path escapes its repository storage directory".into(),
            ),
        }
    }
}
