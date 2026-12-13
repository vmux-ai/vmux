use std::time::Duration;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_ecs::event::{ExplorerNotice, ExplorerNoticeDismissRequest, FileEditNotice};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};

struct EditFailureExpiry;

struct ExplorerNoticeExpiry;

const NOTICE_DURATION: Duration = Duration::from_millis(2400);

pub(super) struct FeedbackPlugin;

impl bevy_app::Plugin for FeedbackPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins((
            UiIpcEventPlugin::<(ExplorerNoticeDismissRequest,)>::default(),
            DeadlinePlugin::<EditFailureExpiry>::default(),
            DeadlinePlugin::<ExplorerNoticeExpiry>::default(),
        ))
        .add_observer(show_edit_failure)
        .add_observer(clear_edit_failure)
        .add_observer(on_edit_failure_expired)
        .add_observer(show_explorer_notice)
        .add_observer(clear_explorer_notice)
        .add_observer(on_explorer_notice_expired)
        .add_observer(dismiss_explorer_notice)
        .add_systems(Update, (expire_edit_failure, expire_explorer_notice));
    }
}

#[derive(EntityEvent)]
pub(crate) struct EditFailure {
    #[event_target]
    target: Entity,
    reason: String,
}

impl EditFailure {
    pub(crate) fn new(target: Entity, reason: String) -> Self {
        Self { target, reason }
    }
}

#[derive(EntityEvent)]
pub(crate) struct ClearEditFailure(#[event_target] pub(crate) Entity);

#[derive(EntityEvent)]
pub(crate) struct ExplorerFeedback {
    #[event_target]
    target: Entity,
    ok: bool,
    message: String,
}

impl ExplorerFeedback {
    pub(crate) fn new(target: Entity, ok: bool, message: String) -> Self {
        Self {
            target,
            ok,
            message,
        }
    }
}

#[derive(EntityEvent)]
struct ClearExplorerNotice(#[event_target] Entity);

#[derive(Component)]
struct EditFailureTimer(Timer);

#[derive(Component)]
struct ExplorerNoticeTimer(Timer);

fn show_edit_failure(trigger: On<EditFailure>, clock: Option<Res<Clock>>, mut commands: Commands) {
    let event = trigger.event();
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
        trigger.event_target(),
        &FileEditNotice {
            reason: Some(event.reason.clone()),
        },
    ));
    let mut entity = commands.entity(trigger.event_target());
    entity.insert(EditFailureTimer(Timer::new(
        NOTICE_DURATION,
        TimerMode::Once,
    )));
    if let Some(clock) = clock.as_deref() {
        entity.insert(Deadline::<EditFailureExpiry>::after(clock, NOTICE_DURATION));
    }
}

fn clear_edit_failure(trigger: On<ClearEditFailure>, mut commands: Commands) {
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
        trigger.event_target(),
        &FileEditNotice::default(),
    ));
    commands
        .entity(trigger.event_target())
        .remove::<(EditFailureTimer, Deadline<EditFailureExpiry>)>();
}

fn on_edit_failure_expired(
    trigger: On<DeadlineReached<EditFailureExpiry>>,
    mut commands: Commands,
) {
    commands.trigger(ClearEditFailure(trigger.entity));
}

fn expire_edit_failure(
    time: Res<Time>,
    mut notices: Query<(Entity, &mut EditFailureTimer)>,
    mut commands: Commands,
) {
    for (entity, mut timer) in &mut notices {
        timer.0.tick(time.delta());
        if !timer.0.just_finished() {
            continue;
        }
        commands.trigger(ClearEditFailure(entity));
    }
}

fn show_explorer_notice(
    trigger: On<ExplorerFeedback>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
        trigger.event_target(),
        &ExplorerNotice {
            ok: event.ok,
            message: Some(event.message.clone()),
        },
    ));
    let mut entity = commands.entity(trigger.event_target());
    entity.insert(ExplorerNoticeTimer(Timer::new(
        NOTICE_DURATION,
        TimerMode::Once,
    )));
    if let Some(clock) = clock.as_deref() {
        entity.insert(Deadline::<ExplorerNoticeExpiry>::after(
            clock,
            NOTICE_DURATION,
        ));
    }
}

fn clear_explorer_notice(trigger: On<ClearExplorerNotice>, mut commands: Commands) {
    commands.trigger(vmux_ecs::FileUiStateWrite::from_event(
        trigger.event_target(),
        &ExplorerNotice::default(),
    ));
    commands
        .entity(trigger.event_target())
        .remove::<(ExplorerNoticeTimer, Deadline<ExplorerNoticeExpiry>)>();
}

fn on_explorer_notice_expired(
    trigger: On<DeadlineReached<ExplorerNoticeExpiry>>,
    mut commands: Commands,
) {
    commands.trigger(ClearExplorerNotice(trigger.entity));
}

fn dismiss_explorer_notice(
    trigger: On<UiEvent<ExplorerNoticeDismissRequest>>,
    mut commands: Commands,
) {
    commands.trigger(ClearExplorerNotice(trigger.event().page));
}

fn expire_explorer_notice(
    time: Res<Time>,
    mut notices: Query<(Entity, &mut ExplorerNoticeTimer)>,
    mut commands: Commands,
) {
    for (entity, mut timer) in &mut notices {
        timer.0.tick(time.delta());
        if timer.0.just_finished() {
            commands.trigger(ClearExplorerNotice(entity));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactive_deadlines_expire_edit_failure_and_explorer_notice() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            FeedbackPlugin,
        ));
        let clock = Clock::fake(1_000);
        app.insert_resource(clock.clone());
        let target = app.world_mut().spawn_empty().id();

        app.world_mut()
            .trigger(EditFailure::new(target, "read only".into()));
        app.world_mut()
            .trigger(ExplorerFeedback::new(target, false, "failed".into()));
        app.update();
        assert!(
            app.world()
                .get::<Deadline<EditFailureExpiry>>(target)
                .is_some()
        );
        assert!(
            app.world()
                .get::<Deadline<ExplorerNoticeExpiry>>(target)
                .is_some()
        );

        vmux_ecs::time::ClockOps(&clock).advance(NOTICE_DURATION);
        app.update();
        assert!(app.world().get::<EditFailureTimer>(target).is_none());
        assert!(app.world().get::<ExplorerNoticeTimer>(target).is_none());
        assert!(
            app.world()
                .get::<Deadline<EditFailureExpiry>>(target)
                .is_none()
        );
        assert!(
            app.world()
                .get::<Deadline<ExplorerNoticeExpiry>>(target)
                .is_none()
        );
    }
}
