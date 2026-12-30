use super::{
    Destination, FinishStep, Job, JournalPath, LeaseCheckout, Phase, Progress, RepositoryGuard,
    RepositoryIdentity, RequestedBranch, RetainStep, RetainedReason, StartIo, cleanup, io, lease,
};
use crate::worktree::WorktreeCommand;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::path::PathBuf;
use std::sync::Arc;
use vmux_ecs::Cwd;

pub(super) struct CustodyPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CustodyPhase {
    Plan,
    Transfer,
}

impl Plugin for CustodyPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (CustodyPhase::Plan, CustodyPhase::Transfer)
                .chain()
                .in_set(CustodySet)
                .after(cleanup::CleanupSet),
        )
        .add_systems(
            Update,
            (plan, plan_return, journal)
                .chain()
                .in_set(CustodyPhase::Plan),
        )
        .add_systems(
            Update,
            (move_directory, observe_move, check_return)
                .chain()
                .in_set(CustodyPhase::Transfer),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CustodySet;

#[derive(Component)]
pub(super) struct Custody {
    pub(super) original: PathBuf,
    pub(super) path: PathBuf,
}

#[derive(Component)]
pub(super) struct Moved;
#[derive(Component)]
pub(super) struct Returned;
#[derive(Component)]
pub(super) struct Inspected;
#[derive(Component)]
struct Returning;

#[derive(Component)]
pub(super) struct Locations {
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
    pub(super) candidates: Vec<PathBuf>,
    pub(super) next: usize,
    pub(super) found: Option<PathBuf>,
    pub(super) error: Option<String>,
}

impl TryFrom<(PathBuf, PathBuf)> for Locations {
    type Error = String;

    fn try_from((source, target): (PathBuf, PathBuf)) -> Result<Self, Self::Error> {
        if !source.is_absolute() || !target.is_absolute() {
            return Err("checkout move paths must be absolute".into());
        }
        let Some(name) = source.file_name() else {
            return Err("checkout move source has no file name".into());
        };
        let nested = target.join(name);
        let mut candidates = vec![source.clone()];
        for path in [&target, &nested] {
            if !candidates.contains(path) {
                candidates.push(path.clone());
            }
        }
        Ok(Self {
            source,
            target,
            candidates,
            next: 0,
            found: None,
            error: None,
        })
    }
}

pub(super) struct ResolvedLocation(pub(super) PathBuf);

impl TryFrom<&Locations> for ResolvedLocation {
    type Error = String;

    fn try_from(locations: &Locations) -> Result<Self, Self::Error> {
        if let Some(error) = &locations.error {
            return Err(error.clone());
        }
        locations
            .found
            .clone()
            .map(Self)
            .ok_or_else(|| "checkout move identity was not found at its recorded locations".into())
    }
}

fn plan(
    operations: Query<(
        Entity,
        &vmux_ecs::Uuid,
        &Destination,
        &Progress,
        Option<&Custody>,
    )>,
    mut commands: Commands,
) {
    for (operation, id, destination, progress, custody) in &operations {
        if progress.0 != Phase::CleanupCustodyPlan {
            continue;
        }
        let Some(parent) = destination.0.parent() else {
            commands.queue(RetainStep(
                operation,
                None,
                "checkout has no custody parent".into(),
            ));
            continue;
        };
        let target = match custody {
            Some(custody) => custody.path.clone(),
            None => parent.join(format!(".vmux-custody-{}", id.0)),
        };
        let locations = match Locations::try_from((destination.0.clone(), target.clone())) {
            Ok(locations) => locations,
            Err(error) => {
                commands.queue(RetainStep(operation, None, error));
                continue;
            }
        };
        commands.entity(operation).insert((
            locations,
            Custody {
                original: destination.0.clone(),
                path: target,
            },
            Progress(Phase::CleanupCustodyJournal),
        ));
    }
}

fn plan_return(
    operations: Query<(Entity, &Custody, &Destination, &Progress)>,
    mut commands: Commands,
) {
    for (operation, custody, destination, progress) in &operations {
        if progress.0 != Phase::CleanupCustodyReturnPlan {
            continue;
        }
        let locations = match Locations::try_from((destination.0.clone(), custody.original.clone()))
        {
            Ok(locations) => locations,
            Err(error) => {
                commands.entity(operation).insert(Returned);
                commands.queue(RetainStep(operation, None, error));
                continue;
            }
        };
        commands.entity(operation).insert((
            locations,
            Returning,
            Progress(Phase::CleanupCustodyJournal),
        ));
    }
}

fn journal(
    operations: Query<(
        Entity,
        &vmux_ecs::Uuid,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Destination,
        &RequestedBranch,
        &JournalPath,
        &LeaseCheckout,
        &Custody,
        &Locations,
        &Progress,
        Option<&Job>,
        Has<Returning>,
        Has<RetainedReason>,
        Has<Moved>,
    )>,
    identities: Query<(
        &lease::Identity,
        &lease::InitialRevision,
        Has<lease::DeleteBranch>,
    )>,
    completed: Query<
        io::BlockingResultData<io::WriteJournalOutcome>,
        io::BlockingResultFilter<io::WriteJournalOutcome>,
    >,
    mut commands: Commands,
) {
    for (
        operation,
        id,
        repository,
        guard,
        destination,
        branch,
        path,
        checkout,
        custody,
        locations,
        progress,
        job,
        returning,
        failed,
        moved,
    ) in &operations
    {
        if !matches!(
            progress.0,
            Phase::CleanupCustodyJournal | Phase::CleanupCustodyRecord
        ) {
            continue;
        }
        let Some(job) = job else {
            let Ok((identity, revision, delete)) = identities.get(checkout.0) else {
                commands.entity(operation).insert(Returned);
                commands.queue(RetainStep(
                    operation,
                    None,
                    "checkout custody evidence is unavailable".into(),
                ));
                continue;
            };
            let data = serde_json::json!({
                "owner": id.0, "repository": repository.0.root,
                "common_dir": repository.0.common_dir, "path": destination.0,
                "branch": branch.0, "delete_branch": delete,
                "observed_identity": identity, "creation_revision": revision.0,
                "custody": custody.path, "move_source": locations.source,
                "move_target": locations.target, "move_candidates": locations.candidates,
            });
            let bytes = match serde_json::to_vec(&data) {
                Ok(bytes) => bytes,
                Err(error) => {
                    commands.entity(operation).insert(Returned);
                    commands.queue(RetainStep(operation, None, error.to_string()));
                    continue;
                }
            };
            commands.queue(StartIo(
                operation,
                io::WriteJournal {
                    path: path.0.clone(),
                    staging: path.0.with_extension("custody-staging"),
                    bytes,
                    guard: Some(Arc::clone(&guard.0)),
                },
            ));
            continue;
        };
        let Ok((outcome, failed_task)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed_task) {
            (Some(io::WriteJournalOutcome(Ok(()))), _) => {
                let next = if progress.0 == Phase::CleanupCustodyJournal {
                    if returning {
                        Phase::CleanupCustodyReturn
                    } else {
                        Phase::CleanupCustodyMove
                    }
                } else if returning || !moved {
                    Phase::Retained
                } else if failed {
                    Phase::CleanupCustodyReturnCheck
                } else {
                    Phase::CleanupReferences
                };
                commands.queue(FinishStep(operation, job.0, next));
            }
            (Some(io::WriteJournalOutcome(Err(error))), _) => {
                commands.entity(operation).insert(Returned);
                commands.queue(RetainStep(operation, Some(job.0), error.clone()));
            }
            (None, Some(failed_task)) => {
                commands.entity(operation).insert(Returned);
                commands.queue(RetainStep(
                    operation,
                    Some(job.0),
                    failed_task.error.to_string(),
                ));
            }
            (None, None) => {}
        }
    }
}

fn move_directory(
    operations: Query<(
        Entity,
        &RepositoryIdentity,
        &RepositoryGuard,
        &Locations,
        &Progress,
        Option<&Job>,
    )>,
    completed: Query<
        io::BlockingResultData<io::RunCommandOutcome>,
        io::BlockingResultFilter<io::RunCommandOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, repository, guard, locations, progress, job) in &operations {
        if !matches!(
            progress.0,
            Phase::CleanupCustodyMove | Phase::CleanupCustodyReturn
        ) {
            continue;
        }
        let Some(job) = job else {
            commands.queue(StartIo(
                operation,
                io::RunCommand(WorktreeCommand {
                    directory: repository.0.root.clone(),
                    arguments: vec![
                        "worktree".into(),
                        "move".into(),
                        locations.source.to_string_lossy().into_owned(),
                        locations.target.to_string_lossy().into_owned(),
                    ],
                    guard: Some(Arc::clone(&guard.0)),
                }),
            ));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        let error = match (outcome, failed) {
            (Some(io::RunCommandOutcome(Ok((_, _, true)))), _) => None,
            (Some(io::RunCommandOutcome(Ok((_, error, _)))), _) => Some(error.trim().to_string()),
            (Some(io::RunCommandOutcome(Err(error))), _) => Some(error.0.clone()),
            (None, Some(failed)) => Some(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Some(error) = error {
            commands.entity(operation).insert(RetainedReason(error));
        }
        commands.queue(FinishStep(operation, job.0, Phase::CleanupCustodyInspect));
    }
}

fn observe_move(
    mut operations: Query<(
        Entity,
        &mut Custody,
        &mut Locations,
        &LeaseCheckout,
        &Progress,
        Option<&Job>,
        Has<Returning>,
    )>,
    identities: Query<&lease::Identity>,
    completed: Query<
        io::BlockingResultData<io::InspectOutcome>,
        io::BlockingResultFilter<io::InspectOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, mut custody, mut locations, checkout, progress, job, returning) in
        &mut operations
    {
        if progress.0 != Phase::CleanupCustodyInspect {
            continue;
        }
        let Some(job) = job else {
            let Some(path) = locations.candidates.get(locations.next) else {
                continue;
            };
            commands.queue(StartIo(operation, io::Inspect(path.clone())));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        if returning {
            commands.entity(operation).insert(Returned);
        }
        let Ok(identity) = identities.get(checkout.0) else {
            commands.queue(RetainStep(
                operation,
                Some(job.0),
                "checkout move identity is unavailable".into(),
            ));
            continue;
        };
        match (outcome, failed) {
            (Some(io::InspectOutcome(Ok(Some(metadata)))), _)
                if lease::IdentityOps(*identity).matches(metadata) =>
            {
                if locations.found.is_some() {
                    locations.error =
                        Some("checkout move identity exists at multiple locations".into());
                } else {
                    locations.found = locations.candidates.get(locations.next).cloned();
                }
            }
            (Some(io::InspectOutcome(Ok(_))), _) => {}
            (Some(io::InspectOutcome(Err(error))), _) => locations.error = Some(error.clone()),
            (None, Some(failed)) => locations.error = Some(failed.error.to_string()),
            (None, None) => {}
        }
        locations.next += 1;
        if locations.candidates.get(locations.next).is_some() {
            commands.queue(FinishStep(operation, job.0, Phase::CleanupCustodyInspect));
            continue;
        }
        let actual = match ResolvedLocation::try_from(&*locations) {
            Ok(path) => path.0,
            Err(error) => {
                commands.entity(operation).insert(Returned);
                commands.queue(RetainStep(operation, Some(job.0), error));
                continue;
            }
        };
        custody.path = actual.clone();
        commands
            .entity(operation)
            .insert(Destination(actual.clone()));
        commands.entity(checkout.0).insert(Cwd(actual.clone()));
        if actual == custody.original {
            commands.entity(operation).remove::<Moved>();
            if !returning {
                commands.entity(operation).insert(RetainedReason(format!(
                    "checkout custody move did not relocate {}",
                    actual.display()
                )));
            }
        } else {
            commands.entity(operation).insert(Moved);
            if returning {
                commands.entity(operation).insert(RetainedReason(format!(
                    "checkout retained at {} because its original path was not restored",
                    actual.display()
                )));
            }
        }
        commands.queue(FinishStep(operation, job.0, Phase::CleanupCustodyRecord));
    }
}

fn check_return(
    operations: Query<(Entity, &Custody, &Progress, Option<&Job>)>,
    completed: Query<
        io::BlockingResultData<io::InspectOutcome>,
        io::BlockingResultFilter<io::InspectOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, custody, progress, job) in &operations {
        if progress.0 != Phase::CleanupCustodyReturnCheck {
            continue;
        }
        let Some(job) = job else {
            commands.queue(StartIo(operation, io::Inspect(custody.original.clone())));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(io::InspectOutcome(Ok(None))), _) => {
                commands.queue(FinishStep(
                    operation,
                    job.0,
                    Phase::CleanupCustodyReturnPlan,
                ));
            }
            _ => {
                commands.entity(operation).insert(Returned);
                commands.queue(RetainStep(
                    operation,
                    Some(job.0),
                    format!(
                        "checkout retained in {} because its original path is occupied or unavailable",
                        custody.path.display(),
                    ),
                ));
            }
        }
    }
}
