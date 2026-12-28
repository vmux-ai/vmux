use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_contract::event::{ExplorerNotice, ExplorerNoticeDismissRequest};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_ecs::{UiEvent, UiIpcEventPlugin};

struct ExplorerNoticeExpiry;

const NOTICE_DURATION: Duration = Duration::from_millis(2400);

pub(super) struct ExplorerFeedbackPlugin;

impl Plugin for ExplorerFeedbackPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiIpcEventPlugin::<(ExplorerNoticeDismissRequest,)>::default(),
            DeadlinePlugin::<ExplorerNoticeExpiry>::default(),
        ))
        .add_observer(show_notice)
        .add_observer(clear_notice)
        .add_observer(on_notice_expired)
        .add_observer(dismiss_notice)
        .add_systems(Update, expire_notice);
    }
}

#[derive(EntityEvent)]
pub(crate) struct ExplorerFeedback {
    #[event_target]
    pub(crate) target: Entity,
    pub(crate) ok: bool,
    pub(crate) message: String,
}

#[derive(EntityEvent)]
struct ClearExplorerNotice(#[event_target] Entity);

#[derive(Component)]
struct ExplorerNoticeTimer(Timer);

fn show_notice(trigger: On<ExplorerFeedback>, clock: Option<Res<Clock>>, mut commands: Commands) {
    let event = trigger.event();
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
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

fn clear_notice(trigger: On<ClearExplorerNotice>, mut commands: Commands) {
    commands.trigger(vmux_contract::FileUiStateWrite::from_event(
        trigger.event_target(),
        &ExplorerNotice::default(),
    ));
    commands
        .entity(trigger.event_target())
        .remove::<(ExplorerNoticeTimer, Deadline<ExplorerNoticeExpiry>)>();
}

fn on_notice_expired(trigger: On<DeadlineReached<ExplorerNoticeExpiry>>, mut commands: Commands) {
    commands.trigger(ClearExplorerNotice(trigger.entity));
}

fn dismiss_notice(trigger: On<UiEvent<ExplorerNoticeDismissRequest>>, mut commands: Commands) {
    commands.trigger(ClearExplorerNotice(trigger.event().page));
}

fn expire_notice(
    time: Res<Time>,
    mut notices: Populated<(Entity, &mut ExplorerNoticeTimer)>,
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
    use vmux_test::TestDriver;

    use super::*;

    #[test]
    fn reactive_deadlines_expire_explorer_notice() {
        let mut app = App::new();
        TestDriver(&mut app).init_harness(1_000);
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            ExplorerFeedbackPlugin,
        ));
        let target = app.world_mut().spawn_empty().id();

        app.world_mut().trigger(ExplorerFeedback {
            target,
            ok: false,
            message: "failed".into(),
        });
        app.update();
        assert!(
            app.world()
                .get::<Deadline<ExplorerNoticeExpiry>>(target)
                .is_some()
        );

        TestDriver(&mut app).advance(NOTICE_DURATION);
        assert!(app.world().get::<ExplorerNoticeTimer>(target).is_none());
        assert!(
            app.world()
                .get::<Deadline<ExplorerNoticeExpiry>>(target)
                .is_none()
        );
    }
}
