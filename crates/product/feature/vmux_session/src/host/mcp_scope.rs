use bevy_app::{App, Plugin, Update};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use bevy_ecs::prelude::*;
use vmux_ecs::page::PageReady;
use vmux_ecs::{EntityTarget, UiStateWrite};

use crate::event::{SessionMcpScopeState, ToggleSessionMcpServer};
use crate::host::session::{SessionView, SessionViews};
use crate::state::ChatUiState;
use crate::{Session, SessionMcpScope, SessionMcpScopeMut};

pub(super) struct McpScopePlugin;

impl Plugin for McpScopePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiEventPlugin::<(ToggleSessionMcpServer, PageReady)>::default())
            .add_observer(apply)
            .add_observer(sync_ready)
            .add_systems(Update, project);
    }
}

fn apply(
    trigger: On<UiInput<ToggleSessionMcpServer>>,
    targets: SessionViews,
    mut scopes: Query<&mut SessionMcpScope>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Some(session) = targets.session(webview) else {
        return;
    };
    let id = trigger.event().payload.id.trim();
    if id.is_empty() {
        return;
    }
    if let Ok(mut scope) = scopes.get_mut(session) {
        SessionMcpScopeMut(&mut scope).toggle(id);
    } else {
        let mut scope = SessionMcpScope::default();
        SessionMcpScopeMut(&mut scope).toggle(id);
        commands.entity(session).insert(scope);
    }
}

fn sync_ready(
    trigger: On<UiInput<PageReady>>,
    targets: SessionViews,
    scopes: Query<&SessionMcpScope>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Some(session) = targets.session(webview) else {
        return;
    };
    let state = scopes
        .get(session)
        .map(SessionMcpScopeState::from)
        .unwrap_or_default();
    commands.trigger(UiStateWrite::<ChatUiState>::from_event(webview, &state));
}

fn project(
    sessions: Query<(Entity, &SessionMcpScope), (With<Session>, Changed<SessionMcpScope>)>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    for (session, scope) in &sessions {
        let state = SessionMcpScopeState::from(scope);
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
    struct Recorded(Vec<(Entity, SessionMcpScopeState)>);

    fn record(trigger: On<UiStateWrite<ChatUiState>>, mut recorded: ResMut<Recorded>) {
        if let Some(scope) = &vmux_ecs::UiStateWriteOps(trigger.event())
            .update()
            .mcp_scope
        {
            recorded.0.push((
                vmux_ecs::UiStateWriteOps(trigger.event()).webview(),
                scope.clone(),
            ));
        }
    }

    #[test]
    fn toggle_session_mcp_server_updates_scope_and_projects_to_attached_view() {
        let mut app = App::new();
        app.init_resource::<Recorded>()
            .add_plugins(McpScopePlugin)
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
            vec![(webview, SessionMcpScopeState::default())]
        );

        app.world_mut().trigger(UiInput {
            webview,
            payload: ToggleSessionMcpServer {
                id: "notion".into(),
            },
        });
        app.update();
        let scope = app.world().get::<SessionMcpScope>(session).unwrap();
        assert!(!crate::SessionMcpScopeOps(scope).is_enabled("notion"));
        assert!(crate::SessionMcpScopeOps(scope).is_enabled("linear"));
        assert_eq!(
            app.world()
                .resource::<Recorded>()
                .0
                .last()
                .unwrap()
                .1
                .disabled_servers,
            vec!["notion".to_string()]
        );

        app.world_mut().trigger(UiInput {
            webview,
            payload: ToggleSessionMcpServer {
                id: "notion".into(),
            },
        });
        app.update();
        assert!(
            crate::SessionMcpScopeOps(app.world().get::<SessionMcpScope>(session).unwrap())
                .is_enabled("notion")
        );
    }
}
