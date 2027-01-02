use std::collections::HashMap;
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_time::{Clock, Deadline, Instant, RetryBackoff, TimePlugin};

pub use components::{
    Operation, OperationAdmitted, OperationBundle, OperationCompleted, OperationError,
    OperationKind, OperationPolicy, OperationRetained, OperationRetry, OperationRetryRequested,
    OperationRetryWaiting, OperationSet, OperationState, OperationTarget, OperationTargetRevision,
    OperationTimeout, OperationValidationError, TargetedOperations,
};
use components::{RetryDeadline, TimeoutDeadline};
use recovery::OperationRecoveryPlugin;

use crate::{FrameSchedulePlugin, FrameSet};

mod components;
mod recovery;
#[cfg(test)]
mod tests;

pub struct OperationPlugin;

impl Plugin for OperationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FrameSchedulePlugin, OperationRecoveryPlugin))
            .register_type::<Operation>()
            .register_type::<OperationKind>()
            .register_type::<OperationState>()
            .register_type::<OperationPolicy>()
            .register_type::<OperationTargetRevision>()
            .register_type::<OperationError>()
            .init_resource::<Sequence>()
            .configure_sets(
                Update,
                (OperationSet::Policy, OperationSet::Admit)
                    .chain()
                    .in_set(FrameSet::Command),
            )
            .configure_sets(PostUpdate, OperationSet::Finish)
            .add_observer(complete)
            .add_observer(stamp_policy)
            .add_observer(on_release_retained)
            .add_observer(attach_target)
            .add_observer(detach_target)
            .add_systems(Update, enforce_supersede.in_set(OperationSet::Policy))
            .add_systems(Update, admit.in_set(OperationSet::Admit))
            .add_systems(
                PostUpdate,
                (finish, admit, cleanup)
                    .chain()
                    .in_set(OperationSet::Finish),
            );
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, With<OperationExpiry>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Operation expiry"), OperationExpiry::default()));
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<TimePlugin>(),
            "OperationPlugin requires vmux_time::TimePlugin"
        );
    }
}

#[derive(Resource, Default)]
struct Sequence(u64);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Arrival(u64);

#[derive(Component)]
struct OperationExpiresAt(Instant);

const OPERATION_RETENTION: Duration = Duration::from_secs(300);

#[derive(Component, Default)]
struct OperationExpiry(Option<Instant>);

#[derive(QueryData)]
struct SupersedeEntryRow {
    kind: &'static OperationKind,
    state: &'static OperationState,
    policy: Option<&'static OperationPolicy>,
    target: Option<&'static OperationTarget>,
    arrival: Option<&'static Arrival>,
}

fn stamp_policy(
    trigger: On<Insert<OperationPolicy>>,
    targets: Query<&TargetedOperations>,
    entries: Query<SupersedeEntryRow, With<Operation>>,
    mut sequence: ResMut<Sequence>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(entry) = entries.get(entity) else {
        return;
    };
    if entry.arrival.is_none() {
        sequence.0 = sequence.0.saturating_add(1);
        commands.entity(entity).try_insert(Arrival(sequence.0));
    }
    if entry.policy != Some(&OperationPolicy::SupersedePrevious)
        || !matches!(
            entry.state,
            OperationState::Pending | OperationState::Running
        )
    {
        return;
    }
    let Some(target) = entry.target else {
        return;
    };
    let Ok(members) = targets.get(target.entity()) else {
        return;
    };
    for other in members.iter() {
        if other == entity {
            continue;
        }
        let Ok(other_entry) = entries.get(other) else {
            continue;
        };
        if other_entry.kind == entry.kind
            && matches!(
                other_entry.state,
                OperationState::Pending | OperationState::Running
            )
        {
            commands
                .entity(other)
                .try_insert(OperationState::Canceled)
                .try_remove::<(
                    OperationAdmitted,
                    OperationRetryWaiting,
                    Deadline<TimeoutDeadline>,
                    RetryBackoff<RetryDeadline>,
                )>();
        }
    }
}

fn attach_target(
    trigger: On<Insert<OperationTarget>>,
    targets: Query<&TargetedOperations>,
    entries: Query<SupersedeEntryRow, With<Operation>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(entry) = entries.get(entity) else {
        return;
    };
    if entry.policy != Some(&OperationPolicy::SupersedePrevious)
        || !matches!(
            entry.state,
            OperationState::Pending | OperationState::Running
        )
    {
        return;
    }
    let Some(target) = entry.target else {
        return;
    };
    let Ok(members) = targets.get(target.entity()) else {
        return;
    };
    for other in members.iter() {
        if other == entity {
            continue;
        }
        let Ok(other_entry) = entries.get(other) else {
            continue;
        };
        if other_entry.kind == entry.kind
            && matches!(
                other_entry.state,
                OperationState::Pending | OperationState::Running
            )
        {
            commands
                .entity(other)
                .try_insert(OperationState::Canceled)
                .try_remove::<(
                    OperationAdmitted,
                    OperationRetryWaiting,
                    Deadline<TimeoutDeadline>,
                    RetryBackoff<RetryDeadline>,
                )>();
        }
    }
}

fn detach_target(
    trigger: On<Remove<OperationTarget>>,
    mut operations: Query<&mut OperationState, (With<Operation>, With<OperationPolicy>)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(mut state) = operations.get_mut(entity) else {
        return;
    };
    if matches!(*state, OperationState::Pending | OperationState::Running) {
        *state = OperationState::Canceled;
    }
    commands.entity(entity).try_remove::<(
        OperationAdmitted,
        OperationRetryWaiting,
        Deadline<TimeoutDeadline>,
        RetryBackoff<RetryDeadline>,
    )>();
}

fn enforce_supersede(
    targets: Query<&TargetedOperations>,
    entries: Query<
        (
            &OperationKind,
            &OperationState,
            Option<&OperationPolicy>,
            Option<&Arrival>,
        ),
        With<Operation>,
    >,
    mut commands: Commands,
) {
    for members in &targets {
        let mut latest = HashMap::<&str, (u64, Entity)>::new();
        for entity in members.iter() {
            let Ok((kind, state, policy, arrival)) = entries.get(entity) else {
                continue;
            };
            if policy == Some(&OperationPolicy::SupersedePrevious)
                && matches!(state, OperationState::Pending | OperationState::Running)
            {
                let rank = (arrival.map_or(0, |value| value.0), entity);
                latest
                    .entry(kind.as_ref())
                    .and_modify(|current| {
                        if rank > *current {
                            *current = rank;
                        }
                    })
                    .or_insert(rank);
            }
        }
        if latest.is_empty() {
            continue;
        }
        for entity in members.iter() {
            let Ok((kind, state, policy, _)) = entries.get(entity) else {
                continue;
            };
            if policy != Some(&OperationPolicy::SupersedePrevious)
                || !matches!(state, OperationState::Pending | OperationState::Running)
            {
                continue;
            }
            if let Some(&(_, winner)) = latest.get(kind.as_ref())
                && entity != winner
            {
                commands
                    .entity(entity)
                    .try_insert(OperationState::Canceled)
                    .try_remove::<(
                        OperationAdmitted,
                        OperationRetryWaiting,
                        Deadline<TimeoutDeadline>,
                        RetryBackoff<RetryDeadline>,
                    )>();
            }
        }
    }
}

fn admit(
    targets: Query<&TargetedOperations>,
    mut entries: Query<
        (
            Entity,
            Option<&OperationPolicy>,
            &mut OperationState,
            Option<&Arrival>,
            Has<OperationAdmitted>,
            Has<OperationRetryWaiting>,
        ),
        With<Operation>,
    >,
    mut commands: Commands,
) {
    for (entity, _, state, _, has_admitted, waiting) in &entries {
        if has_admitted && (*state != OperationState::Running || waiting) {
            commands.entity(entity).try_remove::<OperationAdmitted>();
        }
    }
    for members in &targets {
        let mut running = false;
        let mut next = None::<(u64, Entity)>;
        for entity in members.iter() {
            let Ok((_, policy, state, arrival, has_admitted, waiting)) = entries.get(entity) else {
                continue;
            };
            if policy != Some(&OperationPolicy::SerializePerTarget) {
                continue;
            }
            if *state == OperationState::Running && !waiting {
                running = true;
                if !has_admitted {
                    commands.entity(entity).try_insert(OperationAdmitted);
                }
                continue;
            }
            if *state == OperationState::Pending && !waiting {
                let rank = (arrival.map_or(u64::MAX, |value| value.0), entity);
                if next.is_none_or(|current| rank < current) {
                    next = Some(rank);
                }
            }
        }
        if running {
            continue;
        }
        if let Some((_, entity)) = next
            && let Ok((_, _, mut state, _, _, _)) = entries.get_mut(entity)
        {
            *state = OperationState::Running;
            commands.entity(entity).try_insert(OperationAdmitted);
        }
    }
}

fn complete(
    trigger: On<OperationCompleted>,
    mut operations: Query<&mut OperationState, With<Operation>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(mut state) = operations.get_mut(event.entity) else {
        return;
    };
    if !matches!(*state, OperationState::Pending | OperationState::Running) {
        return;
    }
    let mut entity = commands.entity(event.entity);
    entity.try_remove::<(
        OperationAdmitted,
        OperationRetryWaiting,
        Deadline<TimeoutDeadline>,
        RetryBackoff<RetryDeadline>,
    )>();
    match &event.result {
        Ok(()) => {
            *state = OperationState::Succeeded;
            entity.try_remove::<OperationError>();
        }
        Err(error) => {
            *state = OperationState::Failed;
            let message = if error.trim().is_empty() {
                "Operation failed"
            } else {
                error.as_str()
            };
            entity.try_insert(OperationError(message.to_string()));
        }
    }
}

fn finish(
    operations: Query<(Entity, &OperationState), (With<Operation>, Changed<OperationState>)>,
    clock: Res<Clock>,
    mut expiries: Query<&mut OperationExpiry>,
    mut commands: Commands,
) {
    let mut expiry = expiries.iter_mut().next();
    for (entity, state) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<OperationExpiresAt>();
        } else {
            let deadline = &*clock + OPERATION_RETENTION;
            if let Some(expiry) = expiry.as_deref_mut()
                && expiry.0.is_none_or(|current| deadline < current)
            {
                expiry.0 = Some(deadline);
            }
            commands
                .entity(entity)
                .try_insert(OperationExpiresAt(deadline))
                .try_remove::<(
                    OperationAdmitted,
                    OperationRetryWaiting,
                    Deadline<TimeoutDeadline>,
                    RetryBackoff<RetryDeadline>,
                )>();
        }
    }
}

fn on_release_retained(
    remove: On<Remove<OperationRetained>>,
    operations: Query<&OperationExpiresAt, With<Operation>>,
    mut expiries: Query<&mut OperationExpiry>,
) {
    let Some(mut expiry) = expiries.iter_mut().next() else {
        return;
    };
    if let Ok(expires) = operations.get(remove.event_target())
        && expiry.0.is_none_or(|deadline| expires.0 < deadline)
    {
        expiry.0 = Some(expires.0);
    }
}

fn cleanup(
    operations: Query<(Entity, &OperationExpiresAt, Has<OperationRetained>), With<Operation>>,
    clock: Res<Clock>,
    mut expiries: Query<&mut OperationExpiry>,
    mut commands: Commands,
) {
    let Some(mut expiry) = expiries.iter_mut().next() else {
        return;
    };
    let now = Instant::from(&*clock);
    if expiry.0.is_none_or(|deadline| now < deadline) {
        return;
    }
    let mut next = None::<Instant>;
    for (entity, finished, retained) in &operations {
        if finished.0 <= now && !retained {
            commands.entity(entity).despawn();
        } else if !retained && next.is_none_or(|deadline| finished.0 < deadline) {
            next = Some(finished.0);
        }
    }
    expiry.0 = next;
}
