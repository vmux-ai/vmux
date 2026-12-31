use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::super::custody::Locations;
use super::super::io::{
    self, BlockingResultData as ResultData, BlockingResultDataItem as ResultDataItem,
    BlockingResultFilter as ResultFilter, InspectOutcome,
};
use super::super::lease;
use super::{
    CheckoutRecoveryComplete, Imported, JournalFile, Located, NativeJob, Pending, Record, Recovery,
    RecoveryPhase, StartNativeIo, Unreadable,
};
use crate::state::CheckedOutBranch;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, OperationState};

pub(super) struct RecoveryLocatePlugin;

impl Plugin for RecoveryLocatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (plan_locations, inspect_locations)
                .chain()
                .in_set(RecoveryPhase::Locate),
        )
        .add_systems(
            Update,
            (materialize, complete)
                .chain()
                .in_set(RecoveryPhase::Finalize),
        );
    }
}

fn plan_locations(
    records: Query<(Entity, &Record), (With<JournalFile>, Without<Located>, Without<Locations>)>,
    mut commands: Commands,
) {
    for (file, record) in &records {
        let mut locations = match (&record.move_source, &record.move_target, &record.custody) {
            (Some(source), Some(target), _) => {
                Locations::try_from((source.clone(), target.clone()))
            }
            (None, None, Some(custody))
                if custody.is_absolute() && custody.parent() == record.path.parent() =>
            {
                let mut locations = Locations::try_from((record.path.clone(), custody.clone()));
                if let Ok(locations) = &mut locations
                    && let Some(name) = custody.file_name()
                {
                    let returned = record.path.join(name);
                    if !locations.candidates.contains(&returned) {
                        locations.candidates.push(returned);
                    }
                }
                locations
            }
            (None, None, None) => {
                commands.entity(file).insert(Located);
                continue;
            }
            _ => Err("checkout custody journal contains invalid move paths".into()),
        };
        if let Ok(candidate_locations) = &locations
            && (!candidate_locations.candidates.contains(&record.path)
                || record.observed_identity.is_none()
                || record
                    .move_candidates
                    .as_ref()
                    .is_some_and(|candidates| *candidates != candidate_locations.candidates))
        {
            locations = Err("checkout custody journal contains invalid location evidence".into());
        }
        match locations {
            Ok(locations) => {
                commands.entity(file).insert(locations);
            }
            Err(error) => {
                commands
                    .entity(file)
                    .insert(Unreadable(error))
                    .remove::<Record>();
            }
        }
    }
}

fn inspect_locations(
    mut records: Query<
        (
            Entity,
            &mut Record,
            &mut Locations,
            &ChildOf,
            Option<&NativeJob>,
        ),
        (With<JournalFile>, Without<Located>),
    >,
    completed: Query<ResultData<InspectOutcome>, ResultFilter<InspectOutcome>>,
    mut commands: Commands,
) {
    for (file, mut record, mut locations, root, job) in &mut records {
        let Some(job) = job else {
            let Some(path) = locations.candidates.get(locations.next) else {
                continue;
            };
            commands.queue(StartNativeIo(
                root.parent(),
                file,
                io::Inspect(path.clone()),
                true,
            ));
            continue;
        };
        let Ok(ResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        commands.entity(job.0).try_despawn();
        commands.entity(file).remove::<NativeJob>();
        let Some(identity) = record.observed_identity else {
            commands
                .entity(file)
                .insert(Unreadable(
                    "checkout custody identity is unavailable".into(),
                ))
                .remove::<(Record, Pending)>();
            continue;
        };
        match (outcome, failed) {
            (Some(io::InspectOutcome(Ok(Some(metadata)))), _) if identity == *metadata => {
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
            continue;
        }
        match PathBuf::try_from(&*locations) {
            Ok(actual) => {
                record.path = actual;
                commands.entity(file).insert(Located);
            }
            Err(error) => {
                commands
                    .entity(file)
                    .insert(Unreadable(error))
                    .remove::<Record>();
            }
        }
        commands.entity(file).remove::<Pending>();
    }
}

fn materialize(
    records: Query<(Entity, &Cwd, &Record), (With<JournalFile>, With<Located>)>,
    repositories: Query<(Entity, &lease::CommonDirectory), With<lease::Repository>>,
    leases: Query<lease::LeaseRow, With<lease::Checkout>>,
    mut commands: Commands,
) {
    let mut accepted = HashMap::new();
    let mut imported = HashSet::new();
    for (file, journal, record) in &records {
        if lease::LeaseLookup::from((&leases, record.path.as_path()))
            .0
            .is_some()
            || !imported.insert(record.path.clone())
        {
            commands.entity(file).remove::<Record>();
            continue;
        }
        let repository = match repositories
            .iter()
            .find(|(_, directory)| directory.0 == record.common_dir)
        {
            Some((repository, _)) => repository,
            None => match accepted.get(&record.common_dir) {
                Some(repository) => *repository,
                None => {
                    let repository = commands
                        .spawn((
                            Name::new("Recovered checkout repository"),
                            lease::Repository,
                            Cwd(record.common_dir.clone()),
                            lease::CommonDirectory(record.common_dir.clone()),
                        ))
                        .id();
                    accepted.insert(record.common_dir.clone(), repository);
                    repository
                }
            },
        };
        let mut checkout = commands.spawn((
            Name::new(format!("Recovered managed checkout from {}", record.owner)),
            vmux_ecs::Active,
            lease::Checkout,
            Cwd(record.path.clone()),
            CheckedOutBranch(record.branch.clone()),
            lease::Lease(lease::Phase::Retained),
            lease::JournalPath(journal.0.clone()),
            ChildOf(repository),
        ));
        if let Some(identity) = record.observed_identity {
            checkout.insert(identity);
        }
        if let Some(revision) = &record.creation_revision {
            checkout.insert(lease::InitialRevision(revision.clone()));
        }
        if record.delete_branch {
            checkout.insert(lease::DeleteBranch);
        }
        if record.durable {
            checkout.insert(lease::Durable);
        }
        commands.entity(file).insert(Imported).remove::<Record>();
    }
}

fn complete(
    operations: Query<
        (Entity, &OperationState, Option<&Unreadable>),
        (With<Recovery>, Without<Pending>),
    >,
    pending: Query<&ChildOf, With<Pending>>,
    files: Query<(&ChildOf, Option<&Unreadable>, Has<Imported>)>,
    mut completed: MessageWriter<CheckoutRecoveryComplete>,
    mut commands: Commands,
) {
    for (operation, state, failure) in &operations {
        if *state != OperationState::Running
            || pending.iter().any(|parent| parent.parent() == operation)
        {
            continue;
        }
        let mut imported = 0;
        let mut unreadable = usize::from(failure.is_some());
        for (parent, error, loaded) in &files {
            if parent.parent() != operation {
                continue;
            }
            if loaded {
                imported += 1;
            }
            if let Some(error) = error {
                unreadable += 1;
                tracing::warn!(reason = %error.0, "checkout journal was retained without recovery");
            }
        }
        completed.write(CheckoutRecoveryComplete {
            operation,
            imported,
            unreadable,
        });
        let state = if failure.is_some() {
            OperationState::Failed
        } else {
            OperationState::Succeeded
        };
        commands.entity(operation).insert(state);
    }
}
