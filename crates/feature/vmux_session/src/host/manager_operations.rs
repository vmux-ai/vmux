use std::time::{Duration, Instant};

use bevy::tasks::{IoTaskPool, Task, futures_lite::future};
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_ecs::OperationRetained;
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

pub(super) struct ManagerOperationsPlugin;

impl Plugin for ManagerOperationsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        app.init_resource::<Sequence>()
            .configure_sets(
                Update,
                (PresentationSet, DispatchSet)
                    .chain()
                    .before(crate::mutation::ReceiveSet),
            )
            .configure_sets(Update, FinishSet.after(crate::model::MutationSet))
            .add_plugins((IntakePlugin, DispatchPlugin, FinishPlugin))
            .add_systems(
                Update,
                (drain_timers, expire_presentation, wake_presentation)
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

impl Sequence {
    pub(super) fn next(&mut self) -> Option<vmux_ecs::Order> {
        self.0 = self.0.checked_add(1)?;
        Some(vmux_ecs::Order(self.0))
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
}

impl MutationViews<'_, '_> {
    pub(super) fn stage(&self, target: Entity) -> Option<&StageId> {
        self.stages.requested(target)
    }
    pub(super) fn archive(&self, target: Entity) -> Option<&ArchiveOperation> {
        let mut latest = None;
        for (owner, operation, order, state, _) in &self.archives {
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
        for (owner, operation, _, state, deadline) in &self.archives {
            if owner.entity() == target
                && operation.requester == view
                && deadline.0 > Instant::now()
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

#[derive(Component)]
struct DelayTask(Task<()>);

impl DelayTask {
    fn spawn(
        duration: Duration,
        proxy: Option<bevy::winit::EventLoopProxy<WinitUserEvent>>,
    ) -> Self {
        Self(
            IoTaskPool::get_or_init(bevy::tasks::TaskPool::new).spawn(async move {
                std::thread::sleep(duration);
                if let Some(proxy) = proxy {
                    let _ = proxy.send_event(WinitUserEvent::WakeUp);
                }
            }),
        )
    }
}

fn drain_timers(mut timers: Query<(Entity, &mut DelayTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut timers {
        if future::block_on(future::poll_once(&mut task.0)).is_some() {
            commands.entity(entity).despawn();
        }
    }
}

fn expire_presentation(
    operations: Query<
        (Entity, &PresentationUntil, &ArchiveOperation),
        Without<PresentationExpired>,
    >,
    mut commands: Commands,
) {
    let now = Instant::now();
    let mut views = std::collections::HashSet::new();
    for (entity, deadline, operation) in &operations {
        if deadline.0 > now {
            continue;
        }
        commands.entity(entity).insert(PresentationExpired);
        views.insert(operation.requester);
    }
    for entity in views {
        commands.trigger(super::manager::Project { entity });
    }
}

fn wake_presentation(
    operations: Query<&PresentationUntil, Without<PresentationExpired>>,
    timers: Query<(), With<DelayTask>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    if !timers.is_empty() {
        return;
    }
    let now = Instant::now();
    let mut next = None;
    for deadline in &operations {
        if deadline.0 > now && next.is_none_or(|previous| deadline.0 < previous) {
            next = Some(deadline.0);
        }
    }
    let Some(deadline) = next else {
        return;
    };
    commands.spawn(DelayTask::spawn(
        deadline.saturating_duration_since(now),
        proxy.as_deref().map(|proxy| (**proxy).clone()),
    ));
}
