use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::PageIcon;
use vmux_contract::launcher::StartInlineTransition;
use vmux_contract::session::event::ChatRetrySession;
use vmux_contract::session::mutation::{Mutation, Request as SessionMutationRequest};
use vmux_contract::session::surface::{SessionManagerView, SessionView, SetupTarget, SetupView};
use vmux_contract::session::{Route, Session, SessionId};
use vmux_contract::store::PageRestore;
use vmux_contract::{
    PageNavigation, PageOpenDeferred, PageOpenError, PageOpenHandled, PageOpenTask,
};
use vmux_ecs::{EntityTarget, Loading, PageMetadata, UiEvent};
use vmux_i18n::{TranslationValue, translate, translate_with};

use super::transition::{
    AwaitingAgentTransitionPaint, BeginInlineTransition, InlineTransitionSnapshot,
};
use super::{
    NavigationPhase, PendingPageOpen, PreparingAgentChatView, ReadyPageOpen, TabWorkspacePrep,
};
use crate::host::attach::AcpAgentAttachment;
use crate::host::page_opener::{
    AgentPageOpenWorkspace, PageSurfaceOpener, RetryRequested, SessionOpener,
};

pub(super) struct OpenPlugin;

impl Plugin for OpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(retry)
            .add_systems(Update, release.in_set(NavigationPhase::Release))
            .add_systems(Update, prepare.in_set(NavigationPhase::Prepare))
            .add_systems(
                Update,
                (static_pages, active_sessions, cold_sessions)
                    .chain()
                    .in_set(NavigationPhase::Open),
            );
    }
}

fn retry(
    trigger: On<UiEvent<ChatRetrySession>>,
    views: Query<&ChildOf, With<SessionView>>,
    targets: Query<(&EntityTarget<Session>, Has<SetupTarget>)>,
    setup_views: Query<(), With<SetupView>>,
    sessions: Query<&SessionId, With<Session>>,
    mut opens: MessageWriter<vmux_ecs::PageOpenRequest>,
    mut preferences: MessageWriter<vmux_contract::session::preferences::RetryPreferences>,
    mut commands: Commands,
) {
    let Ok(parent) = views.get(trigger.event_target()) else {
        return;
    };
    let Ok((target, setup_target)) = targets.get(parent.parent()) else {
        return;
    };
    let Ok(id) = sessions.get(vmux_ecs::EntityTargetOps(*target).entity()) else {
        return;
    };
    for kind in [
        vmux_contract::session::preferences::Kind::Models,
        vmux_contract::session::preferences::Kind::Modes,
    ] {
        preferences.write(vmux_contract::session::preferences::RetryPreferences { kind });
    }
    commands
        .entity(vmux_ecs::EntityTargetOps(*target).entity())
        .remove::<(
            crate::host::acp::AcpLaunchStarted,
            crate::host::acp::AcpSpawnQueued,
            crate::host::runtime::PreferencesBlocked,
        )>()
        .insert(RetryRequested);
    opens.write(vmux_ecs::PageOpenRequest {
        target: vmux_ecs::PageOpenTarget::Stack(parent.parent()),
        url: if setup_target || setup_views.contains(trigger.event_target()) {
            Route::Setup.url("vmux")
        } else {
            Route::Session(id.clone()).url("vmux")
        },
        request_id: None,
    });
}

fn prepare(
    tasks: Query<(Entity, &PageOpenTask), PendingPageOpen>,
    transitions: Query<&StartInlineTransition>,
    preparing_views: Query<(Entity, &ChildOf), With<PreparingAgentChatView>>,
    manager_views: Query<(Entity, &ChildOf), With<SessionManagerView>>,
    mut workspaces: TabWorkspacePrep,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut preparing_by_stack: std::collections::HashMap<Entity, Entity> = preparing_views
        .iter()
        .map(|(entity, child_of)| (child_of.parent(), entity))
        .collect();
    let manager_by_stack = manager_views
        .iter()
        .map(|(entity, child_of)| (child_of.parent(), entity))
        .collect::<std::collections::HashMap<_, _>>();
    let mut opened_stacks = std::collections::HashSet::new();
    for (task_entity, task) in &tasks {
        let Some(route) = Route::parse(&task.url) else {
            continue;
        };
        if matches!(route, Route::Setup) {
            continue;
        }
        let transition = transitions.get(task.stack).ok();
        let transition_view = transition.map(|transition| transition.webview).or_else(|| {
            matches!(route, Route::Session(_) | Route::Provider { .. })
                .then(|| manager_by_stack.get(&task.stack).copied())
                .flatten()
        });
        let transition_is_stale = transition
            .and_then(|transition| transition.navigation)
            .is_some_and(|navigation| navigation != task.id);
        if (!preparing_by_stack.contains_key(&task.stack) || transition_is_stale)
            && let Some(view) = transition_view
        {
            commands.queue(BeginInlineTransition {
                route: route.clone(),
                url: task.url.clone(),
                stack: task.stack,
                navigation: task.id,
                view,
            });
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            preparing_by_stack.insert(task.stack, view);
            opened_stacks.insert(task.stack);
        }
        if opened_stacks.contains(&task.stack) {
            commands
                .entity(task_entity)
                .insert((PageOpenDeferred, AwaitingAgentTransitionPaint));
            continue;
        }
        if matches!(route, Route::Manager | Route::Provider { .. }) {
            continue;
        }
        workspaces.prepare_task(task_entity, task, &mut commands);
    }
}

fn release(waiting: Populated<Entity, With<AwaitingAgentTransitionPaint>>, mut commands: Commands) {
    for entity in &waiting {
        commands
            .entity(entity)
            .remove::<(PageOpenDeferred, AwaitingAgentTransitionPaint)>();
    }
}

fn static_pages(
    tasks: Populated<(Entity, &PageOpenTask), ReadyPageOpen>,
    setup_targets: Query<&EntityTarget<Session>, With<SetupTarget>>,
    sessions: Query<(), With<Session>>,
    workspace: AgentPageOpenWorkspace,
    mut surfaces: PageSurfaceOpener,
    mut commands: Commands,
) {
    for (entity, task) in &tasks {
        if !workspace.matches_navigation(task) {
            continue;
        }
        let Some(route) = Route::parse(&task.url) else {
            continue;
        };
        let (url, title, pool_task) = match &route {
            Route::Manager => (
                Route::manager_url(&task.url).unwrap_or_else(|| Route::Manager.url("vmux")),
                translate("sessions-title"),
                Some(entity),
            ),
            Route::Provider { .. } => (task.url.clone(), translate("sessions-title"), None),
            Route::Setup => {
                if setup_targets
                    .get(task.stack)
                    .ok()
                    .is_some_and(|t| sessions.contains(vmux_ecs::EntityTargetOps(*t).entity()))
                {
                    continue;
                }
                commands
                    .entity(task.stack)
                    .remove::<(EntityTarget<Session>, SetupTarget)>();
                (
                    Route::Setup.url("vmux"),
                    translate("onboarding-setup"),
                    Some(entity),
                )
            }
            Route::Session(_) => continue,
        };
        let transition_webview = workspace.transition_webview(task);
        let view = surfaces.acquire(
            task,
            transition_webview,
            &url,
            &title,
            pool_task,
            &mut commands,
        );
        let metadata = PageMetadata {
            url,
            title,
            bg_color: None,
            icon: Default::default(),
        };
        let mut target = commands.entity(view);
        match route {
            Route::Manager => {
                target
                    .remove::<(SessionView, SetupView)>()
                    .insert((metadata, SessionManagerView));
            }
            Route::Provider { .. } => {
                target
                    .remove::<SessionManagerView>()
                    .insert((metadata, SessionView));
            }
            Route::Setup => {
                target
                    .remove::<(SessionView, SessionManagerView)>()
                    .insert((metadata, SetupView));
            }
            Route::Session(_) => {}
        }
        commands.entity(entity).insert(PageOpenHandled);
        if let Some(webview) = transition_webview {
            commands
                .entity(webview)
                .remove::<(PreparingAgentChatView, InlineTransitionSnapshot)>();
        }
        commands
            .entity(task.stack)
            .remove::<StartInlineTransition>();
    }
}

fn active_sessions(
    tasks: Populated<(Entity, &PageOpenTask, Has<PageRestore>), ReadyPageOpen>,
    mut workspace: AgentPageOpenWorkspace,
    mut sessions: SessionOpener,
    mut surfaces: PageSurfaceOpener,
    mut commands: Commands,
) {
    for (entity, task, restoring) in &tasks {
        let Some(route) = workspace
            .matches_navigation(task)
            .then(|| Route::parse(&task.url))
            .flatten()
        else {
            continue;
        };
        let Some(id) = sessions.target_session(task, &route) else {
            continue;
        };
        let Some((s, _, name, cwd, agent, resume, active, kind, psid, retry)) =
            sessions.sessions.iter().find(|(_, c, ..)| *c == &id)
        else {
            continue;
        };
        let Some(anchor) = active.filter(|_| !retry).map(|a| a.0) else {
            continue;
        };
        let session_name = name.as_str().to_string();
        let stored_cwd = cwd.0.clone();
        let (_, agent_name, icon, resume, has_history) =
            match sessions.resolve_agent_and_resume(s, agent, resume, kind.zip(psid)) {
                Ok(resolved) => resolved,
                Err(message) => {
                    commands.entity(entity).insert(PageOpenError { message });
                    continue;
                }
            };
        let default_cwd = match workspace.default_cwd(task, restoring, &route) {
            Ok(cwd) => cwd,
            Err(message) => {
                commands.entity(entity).insert(PageOpenError { message });
                continue;
            }
        };
        let cwd_missing = stored_cwd.as_os_str().is_empty();
        let cwd = if cwd_missing { default_cwd } else { stored_cwd };
        if cwd_missing {
            let change = Mutation::change_workspace(cwd.clone());
            commands.queue(SessionMutationRequest::local(id.clone(), change));
        }
        workspace.bind(task.stack, &cwd, &mut commands);
        if resume.is_some() && !has_history {
            commands.entity(s).insert(Loading);
        }
        sessions.enqueue_initial_prompt(s, task.stack, &mut commands);
        let transition = workspace.transition_webview(task);
        let setup = route == Route::Setup;
        let target_view = if setup {
            transition.or_else(|| surfaces.setup_view(task.stack))
        } else {
            transition
        };
        let (url, title) = if setup {
            let args = [("agent", TranslationValue::String(&agent_name))];
            (
                Route::Setup.url("vmux"),
                translate_with("onboarding-setup-agent", &args),
            )
        } else {
            (Route::Session(id).url("vmux"), session_name)
        };
        let icon = icon.map(PageIcon::favicon).unwrap_or_default();
        surfaces.open_session_view(
            task,
            (s, anchor, setup),
            (url, title, icon),
            target_view,
            &mut commands,
        );
        commands.entity(entity).insert(PageOpenHandled);
        if let Some(webview) = transition {
            commands
                .entity(webview)
                .remove::<(PreparingAgentChatView, InlineTransitionSnapshot)>();
        }
        commands
            .entity(task.stack)
            .remove::<StartInlineTransition>();
    }
}

fn cold_sessions(
    tasks: Populated<(Entity, &PageOpenTask, Has<PageRestore>), ReadyPageOpen>,
    workspace: AgentPageOpenWorkspace,
    sessions: SessionOpener,
    surfaces: PageSurfaceOpener,
    mut commands: Commands,
) {
    for (entity, task, restoring) in &tasks {
        if !workspace.matches_navigation(task) {
            continue;
        }
        let Some(route) = Route::parse(&task.url) else {
            continue;
        };
        let Some(id) = sessions.target_session(task, &route) else {
            continue;
        };
        let Some((session_entity, _, name, stored_cwd, agent, resume, active, kind, psid, retry)) =
            sessions.sessions.iter().find(|(_, c, ..)| *c == &id)
        else {
            commands.entity(entity).insert(PageOpenError {
                message: format!("Session '{}' was not found", id.0),
            });
            continue;
        };
        if active.is_some() && !retry {
            continue;
        }
        let default_cwd = match workspace.default_cwd(task, restoring, &route) {
            Ok(cwd) => cwd,
            Err(message) => {
                commands.entity(entity).insert(PageOpenError { message });
                continue;
            }
        };
        let (agent_id, agent_name, icon, resume, _) = match sessions.resolve_agent_and_resume(
            session_entity,
            agent,
            resume,
            kind.zip(psid),
        ) {
            Ok(resolved) => resolved,
            Err(message) => {
                commands.entity(entity).insert(PageOpenError { message });
                continue;
            }
        };
        let cwd = if stored_cwd.0.as_os_str().is_empty() {
            default_cwd
        } else {
            stored_cwd.0.clone()
        };
        let prompt = sessions.take_deferred_prompt(task.stack, &mut commands);
        let operation = commands
            .spawn((
                AcpAgentAttachment::new(
                    (session_entity, task.stack),
                    agent_id,
                    name.as_str(),
                    agent_name,
                    id.0,
                    cwd,
                    icon,
                    resume,
                ),
                PageNavigation(task.id),
                prompt,
                EntityTarget::<PageOpenTask>::new(entity),
            ))
            .id();
        let transition_webview = workspace.transition_webview(task);
        let target_webview = if route == Route::Setup {
            transition_webview.or_else(|| surfaces.setup_view(task.stack))
        } else {
            transition_webview
        };
        if let Some(webview) = target_webview {
            commands
                .entity(operation)
                .insert(EntityTarget::<SessionView>::new(webview));
        }
        commands.entity(entity).insert(PageOpenDeferred);
    }
}

#[cfg(test)]
mod tests {
    use vmux_contract::{PendingPrompt, PendingPromptAttachments};

    use super::*;
    use crate::host::attachment::DeferredAttachmentPrompt;

    #[test]
    fn deferred_attachment_owns_the_initial_prompt() {
        let mut app = App::new();
        app.insert_resource(bevy_time::Time::<()>::default())
            .add_systems(Update, cold_sessions);
        app.world_mut()
            .spawn(vmux_contract::space::SpaceWorkspaces::default());
        app.world_mut().spawn(crate::AgentSettings {
            acp: vec![crate::AcpAgentConfig {
                id: "claude-acp".into(),
                name: "Claude".into(),
                command: String::new(),
                args: Vec::new(),
                env: Vec::new(),
                cwd: None,
                version: None,
            }],
            ..Default::default()
        });
        let attachment = vmux_api::protocol::AgentAttachment {
            path: "/tmp/image.png".into(),
            name: "image.png".into(),
            mime_type: "image/png".into(),
            size: 3,
        };
        app.world_mut().spawn((
            Session,
            SessionId("s1".into()),
            Name::new("Session 1"),
            vmux_ecs::Cwd("/tmp".into()),
            vmux_contract::session::AgentId("claude-acp".into()),
        ));
        let tab = app
            .world_mut()
            .spawn(vmux_contract::layout::tab::Tab {
                startup_dir: Some("/tmp".into()),
                ..Default::default()
            })
            .id();
        let nav = vmux_ecs::PageOpenId::new();
        let stack = app
            .world_mut()
            .spawn((
                ChildOf(tab),
                PageNavigation(nav),
                PendingPrompt("prompt".into()),
                PendingPromptAttachments(vec![attachment.clone()]),
            ))
            .id();
        app.world_mut().spawn(PageOpenTask {
            id: nav,
            stack,
            url: Route::Session(SessionId("s1".into())).url("vmux"),
            request_id: None,
        });

        app.update();

        let mut prompts = app.world_mut().query::<&DeferredAttachmentPrompt>();
        let deferred = prompts.single(app.world()).unwrap();
        assert_eq!(deferred.text.as_deref(), Some("prompt"));
        assert_eq!(deferred.attachments, vec![attachment]);
        assert!(app.world().get::<PendingPrompt>(stack).is_none());
        assert!(app.world().get::<PendingPromptAttachments>(stack).is_none());
    }
}
