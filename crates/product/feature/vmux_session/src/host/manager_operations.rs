use std::time::Instant;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_ecs::OperationRetained;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_ecs::{OperationPlugin, OperationState, OperationTarget};

use dispatch::DispatchPlugin;
use finish::FinishPlugin;
use intake::IntakePlugin;

#[cfg(test)]
use crate::event::{SessionsArchive, SessionsCleanup, SessionsRestoreDeleted, SessionsStageChange};
#[cfg(test)]
use crate::{ProviderKind, ProviderSessionId};
use crate::{Session, StageId};

mod dispatch;
mod finish;
mod intake;
#[cfg(test)]
mod tests;

struct PresentationExpiry;

pub(super) struct ManagerOperationsPlugin;

impl Plugin for ManagerOperationsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.init_resource::<Sequence>()
            .configure_sets(
                Update,
                (PresentationSet, DispatchSet)
                    .chain()
                    .before(crate::mutation::ReceiveSet),
            )
            .configure_sets(Update, FinishSet.after(crate::model::MutationSet))
            .add_plugins((
                DeadlinePlugin::<PresentationExpiry>::default(),
                IntakePlugin,
                DispatchPlugin,
                FinishPlugin,
            ))
            .add_observer(on_presentation_expired)
            .add_systems(
                Update,
                (arm_presentation, expire_presentation)
                    .chain()
                    .in_set(PresentationSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PresentationSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct DispatchSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FinishSet;

#[derive(Resource, Default)]
pub(super) struct Sequence(u32);

pub(super) struct SequenceMut<'a>(pub(super) &'a mut Sequence);

impl SequenceMut<'_> {
    pub(super) fn next(&mut self) -> Option<vmux_ecs::Order> {
        self.0.0 = self.0.0.checked_add(1)?;
        Some(vmux_ecs::Order(self.0.0))
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct StageReads<'w, 's> {
    pub(super) current: Query<'w, 's, &'static crate::Stage, With<Session>>,
    operations: Query<
        'w,
        's,
        (
            &'static OperationTarget,
            &'static StageOperation,
            &'static vmux_ecs::Order,
            &'static OperationState,
        ),
    >,
}

impl StageReads<'_, '_> {
    pub(super) fn requested(&self, target: Entity) -> Option<&StageId> {
        let mut latest = None;
        for (owner, operation, order, state) in &self.operations {
            if owner.entity() != target
                || !matches!(state, OperationState::Pending | OperationState::Running)
            {
                continue;
            }
            if latest.is_none_or(|(previous, _)| order.0 > previous) {
                latest = Some((order.0, &operation.stage));
            }
        }
        latest.map(|(_, stage)| stage)
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct ArchiveReads<'w, 's> {
    operations: Query<
        'w,
        's,
        (
            &'static OperationTarget,
            &'static ArchiveOperation,
            &'static vmux_ecs::Order,
            &'static OperationState,
        ),
    >,
}

impl ArchiveReads<'_, '_> {
    pub(super) fn requested(&self, target: Entity) -> Option<bool> {
        let mut latest = None;
        for (owner, operation, order, state) in &self.operations {
            if owner.entity() != target
                || !matches!(state, OperationState::Pending | OperationState::Running)
            {
                continue;
            }
            if latest.is_none_or(|(previous, _)| order.0 > previous) {
                latest = Some((order.0, operation.archived));
            }
        }
        latest.map(|(_, archived)| archived)
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct MutationViews<'w, 's> {
    stages: StageReads<'w, 's>,
    archives: Query<
        'w,
        's,
        (
            &'static OperationTarget,
            &'static ArchiveOperation,
            &'static vmux_ecs::Order,
            &'static OperationState,
            &'static PresentationUntil,
            Has<PresentationExpired>,
        ),
    >,
    cleanups: Query<
        'w,
        's,
        (
            &'static OperationTarget,
            &'static CleanupOperation,
            &'static OperationState,
        ),
    >,
    clock: Option<Res<'w, Clock>>,
}

impl MutationViews<'_, '_> {
    pub(super) fn stage(&self, target: Entity) -> Option<&StageId> {
        self.stages.requested(target)
    }
    pub(super) fn archive(&self, target: Entity) -> Option<&ArchiveOperation> {
        let mut latest = None;
        for (owner, operation, order, state, _, _) in &self.archives {
            if owner.entity() != target
                || !matches!(state, OperationState::Pending | OperationState::Running)
            {
                continue;
            }
            if latest.is_none_or(|(previous, _)| order.0 > previous) {
                latest = Some((order.0, operation));
            }
        }
        latest.map(|(_, operation)| operation)
    }
    pub(super) fn leaving(&self, target: Entity, view: Entity) -> bool {
        let now = self
            .clock
            .as_deref()
            .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
        for (owner, operation, _, state, deadline, expired) in &self.archives {
            if !expired
                && owner.entity() == target
                && operation.requester == view
                && deadline.0 > now
                && matches!(state, OperationState::Pending | OperationState::Running)
            {
                return true;
            }
        }
        for (owner, operation, state) in &self.cleanups {
            if owner.entity() == target
                && operation.requester == view
                && matches!(state, OperationState::Pending | OperationState::Running)
            {
                return true;
            }
        }
        false
    }
}

#[derive(Component)]
pub(super) struct StageOperation {
    pub stage: StageId,
    pub(super) source_updated_at: i64,
}

#[derive(Component)]
pub(super) struct ArchiveOperation {
    pub requester: Entity,
    pub archived: bool,
    pub accepted_at: i64,
    pub(super) native: bool,
}

#[derive(Component)]
pub(super) struct CleanupOperation {
    pub requester: Entity,
}

#[derive(Component)]
pub(super) struct RestoreOperation;

#[derive(Component)]
pub(super) struct Dispatched;

#[derive(Component)]
pub(super) struct JournalCommitted;

#[derive(Component)]
pub(super) struct NativeAttempt(pub(super) u64);

#[derive(Component)]
pub(super) struct NativeCompleted(pub(super) bool);

#[derive(Component)]
pub(super) struct PresentationUntil(pub(super) Instant);

#[derive(Component)]
pub(super) struct PresentationExpired;

fn arm_presentation(
    operations: Query<
        (Entity, &PresentationUntil),
        (
            Added<PresentationUntil>,
            Without<PresentationExpired>,
            Without<Deadline<PresentationExpiry>>,
        ),
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let Some(clock) = clock.as_deref() else {
        return;
    };
    let now = vmux_ecs::time::ClockOps(&clock).now();
    for (entity, until) in &operations {
        commands
            .entity(entity)
            .insert(Deadline::<PresentationExpiry>::after(
                clock,
                until.0.saturating_duration_since(now),
            ));
    }
}

fn on_presentation_expired(
    trigger: On<DeadlineReached<PresentationExpiry>>,
    operations: Query<&ArchiveOperation, Without<PresentationExpired>>,
    mut commands: Commands,
) {
    let Ok(operation) = operations.get(trigger.entity) else {
        return;
    };
    commands.entity(trigger.entity).insert(PresentationExpired);
    commands.trigger(super::manager::Project {
        entity: operation.requester,
    });
}

fn expire_presentation(
    operations: Query<
        (Entity, &PresentationUntil, &ArchiveOperation),
        Without<PresentationExpired>,
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let mut views = std::collections::HashSet::new();
    for (entity, deadline, operation) in &operations {
        if deadline.0 > now {
            continue;
        }
        commands
            .entity(entity)
            .insert(PresentationExpired)
            .remove::<Deadline<PresentationExpiry>>();
        views.insert(operation.requester);
    }
    for entity in views {
        commands.trigger(super::manager::Project { entity });
    }
}
