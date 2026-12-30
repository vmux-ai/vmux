use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, Revision};

use super::{
    ApplyPhase, Assign, AssignmentCapacity, Binding, CacheLimits, LastOperation, Phase, Plan,
    Ready, RetireAssignments, SaveAssignment, StagePhase, Store, StoreFailure, StoreRecord,
    StoreRecordFilter, Writing,
};
use crate::cache_document::Envelope;
use crate::flag::{Assignment, Configuration, ValidatedAssignment};

pub(super) struct AllocationsPlugin;

impl bevy_app::Plugin for AllocationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (receive_assignment, receive_retirement)
                .chain()
                .in_set(StagePhase::ReceiveAssignments),
        )
        .add_systems(
            Update,
            (prepare_retirement, prepare_assignment)
                .chain()
                .in_set(StagePhase::PrepareAssignments),
        )
        .add_systems(
            Update,
            (apply_assignment, apply_retirement)
                .chain()
                .in_set(ApplyPhase::Assignments),
        );
    }
}

fn receive_assignment(
    mut requests: MessageReader<SaveAssignment>,
    stores: Query<(), (With<Store>, Without<StoreFailure>)>,
    pending: Query<(&ChildOf, &Assign)>,
    assignments: Query<(&ChildOf, &Assignment)>,
    mut commands: Commands,
) {
    let mut batch = Vec::<(Entity, Assignment)>::new();
    for request in requests.read() {
        if !stores.contains(request.store)
            || ValidatedAssignment::try_from(&request.assignment).is_err()
        {
            continue;
        }
        let assignment = &request.assignment;
        let matches = |other: &Assignment| {
            *other
                == (
                    assignment.environment.as_str(),
                    assignment.generation.as_str(),
                    assignment.flag.as_str(),
                    &assignment.subject,
                )
        };
        if pending
            .iter()
            .any(|(owner, pending)| owner.parent() == request.store && matches(&pending.0))
            || assignments
                .iter()
                .any(|(owner, saved)| owner.parent() == request.store && matches(saved))
            || batch
                .iter()
                .any(|(store, saved)| *store == request.store && matches(saved))
        {
            continue;
        }
        batch.push((request.store, assignment.clone()));
        commands.spawn((
            OperationBundle::named("flags.cache.assignment"),
            ChildOf(request.store),
            Assign(assignment.clone()),
        ));
    }
}

fn prepare_assignment(
    operations: Query<(Entity, &ChildOf, &Assign), Without<Plan>>,
    stores: Query<
        (Has<Store>, Option<(&Revision, &LastOperation)>),
        (With<Ready>, Without<Writing>, Without<StoreFailure>),
    >,
    records: Query<StoreRecord, StoreRecordFilter>,
    limits: Query<&CacheLimits>,
    mut commands: Commands,
) {
    let Ok(limits) = limits.single() else {
        return;
    };
    for (entity, owner, assign) in &operations {
        let store = owner.parent();
        let Ok((is_store, header)) = stores.get(store) else {
            continue;
        };
        let envelope = match (is_store, header) {
            (true, Some((sequence, operation))) => {
                Envelope::try_from((store, sequence, operation, &records))
            }
            _ => Err("cache Store is missing".into()),
        };
        let mut envelope = match envelope {
            Ok(envelope) => envelope,
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
                continue;
            }
        };
        if envelope.assignments.iter().any(|other| {
            *other
                == (
                    assign.0.environment.as_str(),
                    assign.0.generation.as_str(),
                    assign.0.flag.as_str(),
                    &assign.0.subject,
                )
        }) {
            commands.entity(entity).despawn();
            continue;
        }
        let mut bytes = serde_json::to_vec(&assign.0).map_or(usize::MAX, |bytes| bytes.len());
        for assignment in &envelope.assignments {
            bytes = bytes.saturating_add(
                serde_json::to_vec(assignment).map_or(usize::MAX, |bytes| bytes.len()),
            );
            if bytes > limits.assignment_bytes {
                break;
            }
        }
        if envelope.assignments.len() >= limits.assignment_count.min(4096)
            || bytes > limits.assignment_bytes
        {
            commands.entity(store).insert(AssignmentCapacity);
            commands.entity(entity).despawn();
            continue;
        }
        envelope.assignments.push(assign.0.clone());
        let plan = match Plan::try_from(envelope) {
            Ok(plan) => plan,
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
                continue;
            }
        };
        commands.entity(entity).insert((plan, Phase::Write));
        commands.entity(store).insert(Writing(entity));
        break;
    }
}

fn apply_assignment(
    operations: Query<(Entity, &ChildOf, &Plan, &Phase, &Assign)>,
    stores: Query<&Writing, With<Store>>,
    mut commands: Commands,
) {
    for (entity, owner, plan, phase, assign) in &operations {
        if *phase != Phase::Accepted
            || plan.envelope.sequence != plan.sequence
            || plan.envelope.operation != Some(plan.operation)
        {
            continue;
        }
        let store = owner.parent();
        if !stores.get(store).is_ok_and(|writing| writing.0 == entity) {
            continue;
        }
        commands.spawn((
            Name::new(assign.0.flag.clone()),
            ChildOf(store),
            assign.0.clone(),
        ));
        commands
            .entity(store)
            .insert((Revision(plan.sequence), LastOperation(Some(plan.operation))))
            .remove::<Writing>();
        commands.entity(entity).despawn();
    }
}

fn receive_retirement(
    mut requests: MessageReader<RetireAssignments>,
    providers: Query<(&Name, &Binding)>,
    configurations: Query<(&Name, &ChildOf, &Configuration)>,
    stores: Query<(), (With<Store>, Without<StoreFailure>)>,
    pending: Query<&RetireAssignments>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !stores.contains(request.store)
            || request.environment.is_empty()
            || request.flag.is_empty()
            || request.generation.is_empty()
        {
            continue;
        }
        let mut active = false;
        for (key, parent, configuration) in &configurations {
            if key.as_str() != request.flag
                || configuration.experiment_generation.as_deref()
                    != Some(request.generation.as_str())
            {
                continue;
            }
            if providers
                .get(parent.parent())
                .is_ok_and(|(environment, binding)| {
                    environment.as_str() == request.environment && binding.store == request.store
                })
            {
                active = true;
                break;
            }
        }
        if active
            || pending.iter().any(|pending| {
                pending.store == request.store
                    && pending.environment == request.environment
                    && pending.flag == request.flag
                    && pending.generation == request.generation
            })
        {
            continue;
        }
        commands.spawn((
            OperationBundle::named("flags.cache.retire_assignments"),
            ChildOf(request.store),
            request.clone(),
        ));
    }
}

fn prepare_retirement(
    operations: Query<(Entity, &RetireAssignments), Without<Plan>>,
    stores: Query<
        (Has<Store>, Option<(&Revision, &LastOperation)>),
        (With<Ready>, Without<Writing>, Without<StoreFailure>),
    >,
    records: Query<StoreRecord, StoreRecordFilter>,
    mut commands: Commands,
) {
    for (entity, request) in &operations {
        let Ok((is_store, header)) = stores.get(request.store) else {
            continue;
        };
        let envelope = match (is_store, header) {
            (true, Some((sequence, operation))) => {
                Envelope::try_from((request.store, sequence, operation, &records))
            }
            _ => Err("cache Store is missing".into()),
        };
        let mut envelope = match envelope {
            Ok(envelope) => envelope,
            Err(error) => {
                commands.entity(request.store).insert(StoreFailure(error));
                continue;
            }
        };
        envelope.assignments.retain(|assignment| {
            assignment.environment != request.environment
                || assignment.flag != request.flag
                || assignment.generation != request.generation
        });
        let plan = match Plan::try_from(envelope) {
            Ok(plan) => plan,
            Err(error) => {
                commands.entity(request.store).insert(StoreFailure(error));
                continue;
            }
        };
        commands.entity(entity).insert((plan, Phase::Write));
        commands.entity(request.store).insert(Writing(entity));
        break;
    }
}

fn apply_retirement(
    operations: Query<(Entity, &RetireAssignments, &Plan, &Phase)>,
    stores: Query<&Writing>,
    assignments: Query<(Entity, &ChildOf, &Assignment)>,
    mut commands: Commands,
) {
    for (entity, request, plan, phase) in &operations {
        if *phase != Phase::Accepted
            || plan.envelope.sequence != plan.sequence
            || plan.envelope.operation != Some(plan.operation)
            || !stores
                .get(request.store)
                .is_ok_and(|writing| writing.0 == entity)
        {
            continue;
        }
        for (assignment_entity, parent, assignment) in &assignments {
            if parent.parent() == request.store
                && assignment.environment == request.environment
                && assignment.flag == request.flag
                && assignment.generation == request.generation
            {
                commands.entity(assignment_entity).despawn()
            }
        }
        commands
            .entity(request.store)
            .insert((Revision(plan.sequence), LastOperation(Some(plan.operation))))
            .remove::<(Writing, AssignmentCapacity)>();
        commands.entity(entity).despawn();
    }
}
