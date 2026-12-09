use bevy_app::{App, Plugin, Update};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use bevy_ecs::prelude::*;
use vmux_ecs::page::PageReady;
use vmux_ecs::{EntityTarget, UiStateWrite};

use crate::event::{LiveViewState, SetLiveViewPolicy};
use crate::host::session::{SessionView, SessionViews};
use crate::state::ChatUiState;
use crate::{LiveViewPolicy, Session};

pub(super) struct LiveViewPlugin;

impl Plugin for LiveViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiEventPlugin::<(SetLiveViewPolicy, PageReady)>::default())
            .add_observer(apply)
            .add_observer(sync_ready)
            .add_systems(Update, project);
    }
}

fn apply(trigger: On<UiInput<SetLiveViewPolicy>>, targets: SessionViews, mut commands: Commands) {
    let webview = trigger.event().webview;
    let Some(session) = targets.session(webview) else {
        return;
    };
    let payload = trigger.event().payload;
    commands.entity(session).insert(LiveViewPolicy {
        terminal: payload.terminal,
        editor: payload.editor,
        browser: payload.browser,
    });
}

fn sync_ready(
    trigger: On<UiInput<PageReady>>,
    targets: SessionViews,
    policies: Query<&LiveViewPolicy>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Some(session) = targets.session(webview) else {
        return;
    };
    let policy = policies.get(session).copied().unwrap_or_default();
    let state = LiveViewState::from(policy);
    commands.trigger(UiStateWrite::<ChatUiState>::from_event(webview, &state));
}

fn project(
    sessions: Query<(Entity, &LiveViewPolicy), (With<Session>, Changed<LiveViewPolicy>)>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    for (session, policy) in &sessions {
        let state = LiveViewState::from(*policy);
        for (target, children) in &stacks {
            if vmux_ecs::EntityTargetOps(*target).entity() != session {
                continue;
            }
            for webview in children.iter().filter(|entity| views.contains(*entity)) {
                commands.trigger(UiStateWrite::<ChatUiState>::from_event(webview, &state));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Resource, Default)]
    struct Recorded(Vec<(Entity, LiveViewState)>);

    fn record(trigger: On<UiStateWrite<ChatUiState>>, mut recorded: ResMut<Recorded>) {
        if let Some(live_view) = vmux_ecs::UiStateWriteOps(trigger.event())
            .update()
            .live_view
        {
            recorded.0.push((
                vmux_ecs::UiStateWriteOps(trigger.event()).webview(),
                live_view,
            ));
        }
    }

    #[test]
    fn set_live_view_policy_updates_session_and_projects_to_attached_view() {
        let mut app = App::new();
        app.init_resource::<Recorded>()
            .add_plugins(LiveViewPlugin)
            .add_observer(record);
        let session = app.world_mut().spawn(Session).id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let webview = app.world_mut().spawn((SessionView, ChildOf(stack))).id();

        app.world_mut().trigger(UiInput {
            webview,
            payload: PageReady,
        });
        app.update();
        assert_eq!(
            app.world().resource::<Recorded>().0,
            vec![(webview, LiveViewState::default())]
        );

        app.world_mut().trigger(UiInput {
            webview,
            payload: SetLiveViewPolicy {
                terminal: true,
                editor: false,
                browser: true,
            },
        });
        app.update();

        assert_eq!(
            app.world().get::<LiveViewPolicy>(session).copied(),
            Some(LiveViewPolicy {
                terminal: true,
                editor: false,
                browser: true,
            })
        );
        assert_eq!(
            app.world().resource::<Recorded>().0.last().copied(),
            Some((
                webview,
                LiveViewState {
                    terminal: true,
                    editor: false,
                    browser: true,
                }
            ))
        );
    }
}
