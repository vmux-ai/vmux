use super::DecideSet;
use super::DecideStep;
use super::IoWriter;
use super::Loan;
use super::Metadata;
use super::Observation;
use super::Phase;
use super::Processed;
use super::Purpose;
use super::PurposeKind;
use super::Queued;
use super::ReleaseSet;
use super::Removed;
use super::RequestKind;
use super::Root;
use super::Seed;
use super::SeedChecked;
use super::Selected;
use super::Stage;
use super::Submitted;
use super::Usage;
use super::queries::Candidates;
use super::queries::Profiles;
use super::queries::Receipts;
use super::queries::Retention;
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::Io;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::Remove;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::Cwd;
use vmux_ecs::JobWake;
use vmux_ecs::OperationAdmitted;
use vmux_ecs::OperationState;

pub(super) struct ApplyPlugin;

impl bevy_app::Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (collect_removals, remove).chain().in_set(DecideStep::Apply),
        )
        .add_systems(Update, wake.in_set(DecideSet::Wake))
        .add_systems(Update, prune.in_set(Stage::Admit))
        .add_systems(Update, release.in_set(ReleaseSet::Release));
    }
}

fn collect_removals(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    candidates: Candidates,
    profiles: Profiles,
    receipts: Receipts,
    mut io: IoWriter,
) {
    for (entity, _, captured, phase) in &mut requests {
        if *phase != Phase::Removing {
            continue;
        }
        let Ok((checkout, _, _, _)) = facts.get(captured.root) else {
            continue;
        };
        for (receipt, root, purpose, _) in &receipts.done {
            if root.0 != entity {
                continue;
            }
            let Some(target) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::Delete)
            else {
                continue;
            };

            io.commands.entity(*target).insert(Removed);
            for (row, root) in &candidates.measured {
                if root.0 == entity
                    && profiles
                        .parents
                        .get(row)
                        .is_ok_and(|parent| parent.parent() == *target)
                {
                    io.commands.entity(row).insert(Removed);
                }
            }
            io.commands.entity(receipt).despawn();
        }
        for (receipt, root, purpose, PathMetadata(metadata)) in &receipts.metadata {
            if root.0 != entity {
                continue;
            }
            let Some(profile) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::Seed)
            else {
                continue;
            };
            if let Some(metadata) = metadata
                && metadata.is_dir()
            {
                io.commands.spawn((
                    Selected,
                    Seed,
                    Root(entity),
                    Cwd(checkout.target.join(".vmux-seed")),
                    Metadata(metadata.clone()),
                    ChildOf(*profile),
                ));
            }
            io.commands.entity(receipt).despawn();
        }
    }
}

fn remove(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    candidates: Candidates,
    profiles: Profiles,
    receipts: Receipts,
    retention: Retention,
    mut io: IoWriter,
) {
    for (entity, request, captured, mut phase) in &mut requests {
        if *phase != Phase::Removing {
            continue;
        }
        let Ok((checkout, _, _, _)) = facts.get(captured.root) else {
            continue;
        };
        let apply = match request.kind {
            RequestKind::Clean => request.apply,
            RequestKind::Preflight | RequestKind::Finish => true,
            _ => false,
        };
        if receipts.pending.iter().any(|(root, _)| root.0 == entity) {
            continue;
        }
        let Some(target) = candidates.next(entity) else {
            io.commands
                .entity(entity)
                .insert(Processed)
                .remove::<Usage>();
            for (row, root) in &candidates.measured {
                if root.0 == entity {
                    io.commands.entity(row).remove::<Usage>();
                }
            }
            *phase = if matches!(request.kind, RequestKind::Preflight) {
                Phase::FinalCapacity
            } else {
                Phase::Usage
            };
            continue;
        };
        let Ok((_, _, path, metadata, seed, artifact, dep_file)) = candidates.selected.get(target)
        else {
            continue;
        };
        if !path.0.starts_with(&checkout.target) || path.0 == checkout.target {
            io.fail(
                entity,
                Failure::message(format!(
                    "Refusing to delete outside Cargo target: {}",
                    path.0.display()
                )),
            );
            continue;
        }
        let mut ancestor = target;
        let mut lock = None;
        let mut profile = None;
        while let Ok(parent) = profiles.parents.get(ancestor) {
            ancestor = parent.parent();
            if let Ok(value) = profiles.locks.get(ancestor) {
                lock = Some(value.0.clone());
                profile = Some(ancestor);
                break;
            }
            if ancestor == entity {
                break;
            }
        }
        if !artifact && !seed && apply && !retention.seed_checked.contains(entity) {
            io.commands.entity(entity).insert(SeedChecked);
            if let Some(profile) = profile {
                io.request(
                    Inspect(checkout.target.join(".vmux-seed")),
                    entity,
                    Purpose::targeted(PurposeKind::Seed, profile),
                );
                continue;
            }
        }
        if apply
            && let Some(allowed) = &request.allowed_targets
            && !allowed.iter().any(|candidate| candidate == &path.0)
        {
            io.commands.entity(target).insert(Queued);
            continue;
        }
        io.removal_notice(captured.root, &path.0, apply, artifact, dep_file);
        io.commands.entity(target).insert(Queued);
        if !apply {
            continue;
        }
        io.request(
            Remove {
                path: path.0.clone(),
                directory: metadata.0.is_dir(),
                lock,
            },
            entity,
            Purpose::targeted(PurposeKind::Delete, target),
        );
    }
}

fn prune(
    pending: Query<(Entity, &Root, &ChildOf), (With<Io>, Without<Submitted>)>,
    requests: Query<(&super::Captured, &ChildOf, Option<&super::Failed>)>,
    attempts: Query<&crate::Attempt>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, root, parent) in &pending {
        let Ok((captured, request_parent, failed)) = requests.get(root.0) else {
            continue;
        };
        if failed.is_some()
            || parent.parent() != root.0
            || request_parent.parent() != captured.root
            || !attempts
                .get(root.0)
                .is_ok_and(|attempt| attempt.0 == captured.attempt)
            || !states
                .get(captured.root)
                .is_ok_and(|state| *state == OperationState::Running)
        {
            commands
                .entity(entity)
                .insert((Submitted, OperationState::Canceled))
                .remove::<OperationAdmitted>();
        }
    }
}

fn wake(
    requests: Query<
        Entity,
        (
            With<super::Request>,
            Without<super::Complete>,
            Without<super::Failed>,
        ),
    >,
    io: Query<(&Root, &OperationState), With<Io>>,
    observations: Query<&Observation>,
    facts: crate::process_observation::Facts,
    wake: Res<JobWake>,
) {
    for entity in &requests {
        if observations
            .get(entity)
            .is_ok_and(|observation| !facts.drained(observation.0))
        {
            continue;
        }
        if !io
            .iter()
            .any(|(root, state)| root.0 == entity && *state == OperationState::Running)
        {
            wake.0.wake_by_ref();
        }
    }
}

fn release(
    requests: Query<
        Entity,
        (
            With<super::Request>,
            Or<(With<super::Failed>, With<super::Complete>)>,
        ),
    >,
    flights: Query<(&Root, &Flight)>,
    observations: Query<&Observation>,
    facts: crate::process_observation::Facts,
    rows: Query<(Entity, &Root, &ChildOf)>,
    mut commands: Commands,
) {
    for entity in &requests {
        if observations
            .get(entity)
            .is_ok_and(|observation| !facts.drained(observation.0))
        {
            continue;
        }
        if flights
            .iter()
            .any(|(root, flight)| root.0 == entity && FlightPending::from(flight).0)
        {
            continue;
        }
        for (row, root, parent) in &rows {
            if root.0 == entity && parent.parent() == entity {
                commands.entity(row).despawn();
            }
        }
        commands.entity(entity).remove::<Loan>();
    }
}
