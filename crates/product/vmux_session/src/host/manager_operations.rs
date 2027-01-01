use std::collections::HashSet;
use std::time::Instant;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
#[cfg(test)]
use vmux_ecs::{OperationRetained, OperationState};

use dispatch::DispatchPlugin;
use finish::FinishPlugin;
use intake::IntakePlugin;

use crate::StageId;
#[cfg(test)]
use crate::event::{SessionsArchive, SessionsCleanup, SessionsRestoreDeleted, SessionsStageChange};
#[cfg(test)]
use crate::{ProviderKind, ProviderSessionId};

mod dispatch;
mod finish;
mod intake;
#[cfg(test)]
mod tests;

struct PresentationExpiry;

pub(super) struct ManagerOperationsPlugin;

impl Plugin for ManagerOperationsPlugin {
    fn build(&self, app: &mut App) {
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
pub(super) struct Sequence(pub(super) u32);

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
#[component(storage = "SparseSet")]
pub(super) struct Dispatched;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct JournalCommitted;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct NativeAttempt(pub(super) u64);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct NativeCompleted(pub(super) bool);

#[derive(Component)]
pub(super) struct PresentationUntil(pub(super) Instant);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct PresentationExpired;

fn arm_presentation(
    operations: Populated<
        (Entity, &PresentationUntil),
        (
            Added<PresentationUntil>,
            Without<PresentationExpired>,
            Without<Deadline<PresentationExpiry>>,
        ),
    >,
    If(clock): If<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock.now();
    for (entity, until) in &operations {
        commands
            .entity(entity)
            .insert(Deadline::<PresentationExpiry>::from((
                &*clock,
                until.0.saturating_duration_since(now),
            )));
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
    operations: Populated<
        (Entity, &PresentationUntil, &ArchiveOperation),
        Without<PresentationExpired>,
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let mut views = HashSet::new();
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
