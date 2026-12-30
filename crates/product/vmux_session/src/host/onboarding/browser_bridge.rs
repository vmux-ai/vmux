use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_contract::agent::AgentRequestApplySet;
use vmux_contract::browser::{BrowserAuthDismissed, BrowserAuthTarget, BrowserSource};
use vmux_ecs::{EntityTarget, EntityTargetOps, UiEvent};

use super::super::{SessionView, SessionViews};
use crate::{RunState, Session, SessionId, SetupPending};

pub(super) struct BrowserBridgePlugin;

impl Plugin for BrowserBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_auth_dismissed).add_systems(
            Update,
            (sync_browser_sources, sync_browser_auth_targets)
                .chain()
                .after(vmux_transport::ServiceMessageSet)
                .before(AgentRequestApplySet),
        );
    }
}

fn sync_browser_sources(
    targets: Populated<
        (
            Entity,
            Option<&EntityTarget<Session>>,
            Option<&BrowserSource>,
        ),
        Or<(With<EntityTarget<Session>>, With<BrowserSource>)>,
    >,
    sessions: Query<(&SessionId, Has<SetupPending>), With<Session>>,
    mut commands: Commands,
) {
    for (entity, target, current) in &targets {
        let next = target.and_then(|target| {
            let session = EntityTargetOps(*target).entity();
            let (id, auth_pending) = sessions.get(session).ok()?;
            Some(BrowserSource {
                entity: session,
                id: id.0.clone(),
                auth_pending,
            })
        });
        match next {
            Some(next) if current != Some(&next) => {
                commands.entity(entity).insert(next);
            }
            None if current.is_some() => {
                commands.entity(entity).remove::<BrowserSource>();
            }
            _ => {}
        }
    }
}

fn sync_browser_auth_targets(
    candidates: Populated<
        (Entity, Has<SessionView>, Option<&BrowserAuthTarget>),
        Or<(With<SessionView>, With<BrowserAuthTarget>)>,
    >,
    views: SessionViews,
    sessions: Query<(Has<SetupPending>, Option<&RunState>), With<Session>>,
    mut commands: Commands,
) {
    for (entity, is_view, current) in &candidates {
        let expected = is_view
            .then(|| views.session(entity))
            .flatten()
            .and_then(|session| {
                let (pending, state) = sessions.get(session).ok()?;
                (pending && !matches!(state, Some(RunState::Errored)))
                    .then_some(BrowserAuthTarget { source: session })
            });
        match expected {
            Some(next) if current != Some(&next) => {
                commands.entity(entity).insert(next);
            }
            None if current.is_some() => {
                commands.entity(entity).remove::<BrowserAuthTarget>();
            }
            _ => {}
        }
    }
}

fn on_auth_dismissed(trigger: On<BrowserAuthDismissed>, mut commands: Commands) {
    commands.trigger(UiEvent {
        page: trigger.event().view,
        payload: crate::onboarding::ChatCancelSetup,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Resource, Default)]
    struct Cancelled(Vec<Entity>);

    fn record_cancel(
        trigger: On<UiEvent<crate::onboarding::ChatCancelSetup>>,
        mut cancelled: ResMut<Cancelled>,
    ) {
        cancelled.0.push(trigger.event().page);
    }

    #[test]
    fn browser_source_and_auth_target_track_setup_lifecycle_and_errors() {
        let mut app = App::new();
        app.init_resource::<Cancelled>()
            .add_plugins(BrowserBridgePlugin)
            .add_observer(record_cancel);

        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("source".into()),
                SetupPending,
                RunState::Idle,
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let view = app.world_mut().spawn((SessionView, ChildOf(stack))).id();

        app.update();
        assert_eq!(
            app.world().get::<BrowserSource>(stack),
            Some(&BrowserSource {
                entity: session,
                id: "source".into(),
                auth_pending: true,
            })
        );
        assert_eq!(
            app.world().get::<BrowserAuthTarget>(view),
            Some(&BrowserAuthTarget { source: session })
        );

        *app.world_mut()
            .get_mut::<crate::Preparation>(session)
            .unwrap() = crate::Preparation {
            phase: crate::PreparationPhase::Preparing,
            ..Default::default()
        };
        app.update();
        assert_eq!(
            app.world().get::<BrowserAuthTarget>(view),
            Some(&BrowserAuthTarget { source: session })
        );

        *app.world_mut().get_mut::<RunState>(session).unwrap() = RunState::Errored;
        app.update();
        assert!(app.world().get::<BrowserAuthTarget>(view).is_none());

        *app.world_mut().get_mut::<RunState>(session).unwrap() = RunState::Idle;
        app.update();
        assert_eq!(
            app.world().get::<BrowserAuthTarget>(view),
            Some(&BrowserAuthTarget { source: session })
        );

        app.world_mut().entity_mut(session).remove::<SetupPending>();
        app.update();
        assert!(app.world().get::<BrowserAuthTarget>(view).is_none());
        assert_eq!(
            app.world().get::<BrowserSource>(stack),
            Some(&BrowserSource {
                entity: session,
                id: "source".into(),
                auth_pending: false,
            })
        );

        app.world_mut().trigger(BrowserAuthDismissed { view });
        app.world_mut().flush();
        assert_eq!(app.world().resource::<Cancelled>().0, vec![view]);

        app.world_mut()
            .entity_mut(stack)
            .remove::<EntityTarget<Session>>();
        app.update();
        assert!(app.world().get::<BrowserSource>(stack).is_none());
    }
}
