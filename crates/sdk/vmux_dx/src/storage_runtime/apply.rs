use super::Artifact;
use super::Cache;
use super::Captured;
use super::DecideSet;
use super::DecideStep;
use super::DepFile;
use super::Failed;
use super::Increment;
use super::Loan;
use super::Lock;
use super::Metadata;
use super::Observation;
use super::Phase;
use super::Processed;
use super::Protected;
use super::Purpose;
use super::PurposeKind;
use super::Queued;
use super::Received;
use super::ReleaseSet;
use super::Removed;
use super::RequestKind;
use super::Root;
use super::Seed;
use super::SeedChecked;
use super::Spec;
use super::Stage;
use super::StorageIoJob;
use super::StorageRuntimePlugin;
use super::Submitted;
use super::Usage;
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::process_observation;
use crate::storage_runtime::jobs::Done;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::Io;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::Remove;
use crate::tui::Notice;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::Cwd;
use vmux_ecs::JobWake;
use vmux_ecs::OperationAdmitted;
use vmux_ecs::OperationState;
use vmux_ecs::Selected;

pub(super) struct ApplyPlugin;

impl bevy_app::Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (collect_removals, finish_removals, remove)
                .chain()
                .in_set(DecideStep::Apply),
        )
        .add_systems(Update, wake.in_set(DecideSet::Wake))
        .add_systems(Update, prune.in_set(Stage::Admit))
        .add_systems(Update, release.in_set(ReleaseSet::Release));
    }
}

fn collect_removals(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    measured: Query<(Entity, &Root, &ChildOf), Or<(With<Cache>, With<Increment>)>>,
    done_receipts: Query<(Entity, &Root, &Purpose, &Done)>,
    metadata_receipts: Query<(Entity, &Root, &Purpose, &PathMetadata)>,
    mut commands: Commands,
) {
    for request in &mut requests {
        if *request.phase != Phase::Removing {
            continue;
        }
        let entity = request.entity;
        let Ok(fact) = facts.get(request.captured.root) else {
            continue;
        };
        let checkout = fact.checkout;
        for (receipt, root, purpose, _) in &done_receipts {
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

            commands.entity(*target).insert(Removed);
            for (row, root, parent) in &measured {
                if root.0 == entity && parent.parent() == *target {
                    commands.entity(row).insert(Removed);
                }
            }
            commands.entity(receipt).despawn();
        }
        for (receipt, root, purpose, PathMetadata(metadata)) in &metadata_receipts {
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
                commands.spawn((
                    Selected::<StorageRuntimePlugin>::new(),
                    Seed,
                    Root(entity),
                    Cwd(checkout.target.join(".vmux-seed")),
                    Metadata(metadata.clone()),
                    ChildOf(*profile),
                ));
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn finish_removals(
    mut requests: Query<(Entity, &Spec, &mut Phase), super::queries::ActiveRequest>,
    selected: Query<
        &Root,
        (
            With<Selected<StorageRuntimePlugin>>,
            Without<Protected>,
            Without<Removed>,
            Without<Queued>,
        ),
    >,
    measured: Query<(Entity, &Root), Or<(With<Cache>, With<Increment>)>>,
    pending: Query<&Root, (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, request, mut phase) in &mut requests {
        if *phase != Phase::Removing || pending.iter().any(|root| root.0 == entity) {
            continue;
        }
        if selected.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        commands.entity(entity).insert(Processed).remove::<Usage>();
        for (row, root) in &measured {
            if root.0 == entity {
                commands.entity(row).remove::<Usage>();
            }
        }
        *phase = match request.kind {
            RequestKind::Preflight => Phase::FinalCapacity,
            _ => Phase::Usage,
        };
    }
}

fn remove(
    requests: Query<
        (Entity, &Spec, &Captured, &Phase, Has<SeedChecked>),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    selected: Query<
        (
            Entity,
            &Root,
            &Cwd,
            &Metadata,
            Has<Seed>,
            Has<Artifact>,
            Has<DepFile>,
        ),
        (
            With<Selected<StorageRuntimePlugin>>,
            Without<Protected>,
            Without<Removed>,
            Without<Queued>,
        ),
    >,
    hierarchy: Query<(Option<&ChildOf>, Option<&Lock>)>,
    pending: Query<&Root, (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, request, captured, phase, seed_checked) in &requests {
        if *phase != Phase::Removing || pending.iter().any(|root| root.0 == entity) {
            continue;
        }
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let checkout = fact.checkout;
        let apply = match request.kind {
            RequestKind::Clean => request.apply,
            RequestKind::Preflight | RequestKind::Finish => true,
            _ => false,
        };
        let mut chosen = None;
        for (row, owner, _, _, seed, _, _) in &selected {
            if owner.0 != entity {
                continue;
            }
            if seed {
                chosen = Some(row);
                break;
            }
            if chosen.is_none() {
                chosen = Some(row);
            }
        }
        let Some(target) = chosen else {
            continue;
        };
        let Ok((_, _, path, metadata, seed, artifact, dep_file)) = selected.get(target) else {
            continue;
        };
        if !path.0.starts_with(&checkout.target) || path.0 == checkout.target {
            let msg = format!(
                "Refusing to delete outside Cargo target: {}",
                path.0.display()
            );
            commands
                .entity(entity)
                .insert(Failed(Failure::message(msg)));
            continue;
        }
        let (mut profile, mut lock, mut cursor) = (None, None, target);
        while let Ok((Some(parent), _)) = hierarchy.get(cursor) {
            cursor = parent.parent();
            if let Ok((_, Some(value))) = hierarchy.get(cursor) {
                (profile, lock) = (Some(cursor), Some(value.0.clone()));
                break;
            }
            if cursor == entity {
                break;
            }
        }
        if !artifact && !seed && apply && !seed_checked {
            commands.entity(entity).insert(SeedChecked);
            if let Some(profile) = profile {
                commands.queue(StorageIoJob {
                    job: Inspect(checkout.target.join(".vmux-seed")),
                    root: entity,
                    purpose: Purpose::targeted(PurposeKind::Seed, profile),
                });
                continue;
            }
        }
        if apply
            && request
                .allowed_targets
                .as_ref()
                .is_some_and(|allowed| !allowed.iter().any(|c| c == &path.0))
        {
            commands.entity(target).insert(Queued);
            continue;
        }
        let notice = match (apply, artifact, dep_file) {
            (false, _, false) => Some(format!("Build storage: would remove {}", path.0.display())),
            (true, true, _) => Some(format!(
                "Build storage: removing old local app {}",
                path.0.display()
            )),
            (true, false, false) => Some(format!("Build storage: removing {}", path.0.display())),
            _ => None,
        };
        if let Some(text) = notice {
            commands.write_message(Notice::from((Some(captured.root), text)));
        }
        commands.entity(target).insert(Queued);
        if apply {
            commands.queue(StorageIoJob {
                job: Remove {
                    path: path.0.clone(),
                    directory: metadata.0.is_dir(),
                    lock,
                },
                root: entity,
                purpose: Purpose::targeted(PurposeKind::Delete, target),
            });
        }
    }
}

fn prune(
    pending: Query<(Entity, &Root, &ChildOf), (With<Io>, Without<Submitted>)>,
    requests: Query<(&Captured, &ChildOf, Option<&Failed>)>,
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
        (Entity, Option<&Observation>),
        (With<Spec>, Without<super::Complete>, Without<Failed>),
    >,
    io: Query<(&Root, &OperationState), With<Io>>,
    drained: Query<(), With<process_observation::Drained>>,
    wake: Res<JobWake>,
) {
    for (entity, observation) in &requests {
        if observation.is_some_and(|observation| !drained.contains(observation.0)) {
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
        (Entity, Option<&Observation>),
        (With<Spec>, Or<(With<Failed>, With<super::Complete>)>),
    >,
    flights: Query<(&Root, &Flight)>,
    drained: Query<(), With<process_observation::Drained>>,
    rows: Query<(Entity, &Root, &ChildOf)>,
    mut commands: Commands,
) {
    for (entity, observation) in &requests {
        if observation.is_some_and(|observation| !drained.contains(observation.0)) {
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
