use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::session::SessionRouteUrl;
use vmux_api::{PageIcon, VmuxRoute};
use vmux_contract::launcher::StartInlineTransition;
use vmux_contract::layout::tab::{Tab, TabWorkspace};
use vmux_contract::session::event::ChatRetrySession;
use vmux_contract::session::mutation::{Mutation, MutationKind, Request as SessionMutationRequest};
use vmux_contract::session::preferences;
use vmux_contract::session::surface::{SessionView, SetupTarget, SetupView};
use vmux_contract::session::{
    AgentConversationTitle, QueuedPrompts, Route, Session, SessionId, SessionManagerRoute,
    TitlePending,
};
use vmux_contract::{
    PageNavigation, PageOpenDeferred, PageOpenHandled, PageOpenTask, PendingPrompt,
    PendingPromptAttachments,
};
use vmux_ecs::{EntityTarget, Loading, UiEvent};
use vmux_i18n::{TranslationValue, translate, translate_with};

use super::resolve::{ResolvedSessionAgent, ResolvedSessionCwd, ResolvedSessionOpen};
use super::surface::{AcquireSessionSurface, AcquireStaticSurface, SurfacePlugin};
use super::transition::{AwaitingAgentTransitionPaint, InlineTransitionSnapshot};
use super::{NavigationPhase, OpenPhase, PreparingAgentChatView, ReadyPageOpen};
use crate::host::acp::{AcpLaunchStarted, AcpSpawnQueued};
use crate::host::attach::AcpAgentAttachment;
use crate::host::attachment::DeferredAttachmentPrompt;
use crate::host::page_opener::RetryRequested;
use crate::host::runtime::PreferencesBlocked;

pub(super) struct OpenPlugin;

impl Plugin for OpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SurfacePlugin)
            .add_observer(retry)
            .add_systems(Update, release.in_set(NavigationPhase::Release))
            .add_systems(Update, static_pages.in_set(OpenPhase::Static))
            .add_systems(
                Update,
                (prepare_active_sessions, active_sessions, cold_sessions)
                    .chain()
                    .in_set(OpenPhase::Session),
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
    mut preferences: MessageWriter<preferences::RetryPreferences>,
    mut commands: Commands,
) {
    let Ok(parent) = views.get(trigger.event_target()) else {
        return;
    };
    let Ok((target, setup_target)) = targets.get(parent.parent()) else {
        return;
    };
    let Ok(id) = sessions.get(Entity::from(*target)) else {
        return;
    };
    for kind in [preferences::Kind::Models, preferences::Kind::Modes] {
        preferences.write(preferences::RetryPreferences { kind });
    }
    commands
        .entity(Entity::from(*target))
        .remove::<(AcpLaunchStarted, AcpSpawnQueued, PreferencesBlocked)>()
        .insert(RetryRequested);
    opens.write(vmux_ecs::PageOpenRequest {
        target: vmux_ecs::PageOpenTarget::Stack(parent.parent()),
        url: if setup_target || setup_views.contains(trigger.event_target()) {
            String::from(SessionRouteUrl(&Route::Setup, "vmux"))
        } else {
            String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"))
        },
        request_id: None,
    });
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
    navigations: Query<&PageNavigation>,
    transitions: Query<&StartInlineTransition>,
    setup_targets: Query<&EntityTarget<Session>, With<SetupTarget>>,
    sessions: Query<(), With<Session>>,
    mut commands: Commands,
) {
    for (entity, task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|nav| nav.0 == task.id)
        {
            continue;
        }
        let Some(route) = Route::try_from(task.url.as_str()).ok() else {
            continue;
        };
        let (url, title, pool_task) = match &route {
            Route::Manager => (
                Option::<String>::from(SessionManagerRoute(&task.url))
                    .unwrap_or_else(|| String::from(SessionRouteUrl(&Route::Manager, "vmux"))),
                translate("sessions-title"),
                Some(entity),
            ),
            Route::Provider { .. } => (task.url.clone(), translate("sessions-title"), None),
            Route::Setup => {
                if setup_targets
                    .get(task.stack)
                    .ok()
                    .is_some_and(|t| sessions.contains(Entity::from(*t)))
                {
                    continue;
                }
                commands
                    .entity(task.stack)
                    .remove::<(EntityTarget<Session>, SetupTarget)>();
                (
                    String::from(SessionRouteUrl(&Route::Setup, "vmux")),
                    translate("onboarding-setup"),
                    Some(entity),
                )
            }
            Route::Session(_) => continue,
        };
        let transition_webview = transitions
            .get(task.stack)
            .ok()
            .map(|transition| transition.webview)
            .filter(|_| {
                VmuxRoute::try_from(task.url.as_str())
                    .ok()
                    .is_some_and(|route| {
                        route.as_ref().host_str() == Some("sessions")
                            && Vec::<&str>::from(&route).get(1).is_none()
                    })
            });
        commands.trigger(AcquireStaticSurface {
            stack: task.stack,
            navigation: task.id,
            transition_webview,
            url,
            title,
            pool_task,
            route,
        });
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

fn prepare_active_sessions(
    tasks: Populated<
        (
            &PageOpenTask,
            &ResolvedSessionOpen,
            &ResolvedSessionCwd,
            &ResolvedSessionAgent,
        ),
        ReadyPageOpen,
    >,
    pending: Query<(&PendingPrompt, Option<&PendingPromptAttachments>)>,
    mut queues: QueuedPrompts,
    mut nodes: Query<(
        Option<&mut Tab>,
        Option<&mut TabWorkspace>,
        Option<&ChildOf>,
    )>,
    mut commands: Commands,
) {
    for (task, open, default_cwd, agent) in &tasks {
        if agent.active_anchor.is_none() {
            continue;
        }
        let cwd = if agent.stored_cwd.as_os_str().is_empty() {
            let cwd = default_cwd.0.clone();
            commands.queue(SessionMutationRequest::from((
                open.id.clone(),
                Mutation {
                    cwd: Some(cwd.clone()),
                    ..Mutation::from(MutationKind::ChangeWorkspace)
                },
            )));
            cwd
        } else {
            agent.stored_cwd.clone()
        };
        let mut current = task.stack;
        let tab_entity = loop {
            match nodes.get(current) {
                Ok((Some(_), ..)) => break Some(current),
                Ok((None, _, Some(parent))) => current = parent.parent(),
                _ => break None,
            }
        };
        if let Some(tab_entity) = tab_entity
            && let Ok((tab, workspace, _)) = nodes.get_mut(tab_entity)
        {
            let cwd_text = cwd.to_string_lossy().into_owned();
            if let Some(mut tab) = tab {
                tab.startup_dir = Some(cwd_text.clone());
            }
            if let Some(mut workspace) = workspace {
                workspace.project_dir.clone_from(&cwd_text);
            } else {
                commands.entity(tab_entity).insert(TabWorkspace {
                    project_dir: cwd_text,
                });
            }
        }
        if agent.resume.is_some() && !agent.has_history {
            commands.entity(open.session).insert(Loading);
        }
        if let Ok((prompt, attachments)) = pending.get(task.stack) {
            let files = attachments.map(|a| a.0.clone()).unwrap_or_default();
            if !prompt.0.trim().is_empty() || !files.is_empty() {
                if let Ok(title) = AgentConversationTitle::try_from(prompt.0.as_str()) {
                    commands.entity(open.session).insert((title, TitlePending));
                }
                queues.enqueue(open.session, prompt.0.clone(), files, false);
                commands
                    .entity(task.stack)
                    .remove::<(PendingPrompt, PendingPromptAttachments)>();
            }
        }
    }
}

fn active_sessions(
    tasks: Populated<
        (
            Entity,
            &PageOpenTask,
            &ResolvedSessionOpen,
            &ResolvedSessionAgent,
        ),
        ReadyPageOpen,
    >,
    transitions: Query<&StartInlineTransition>,
    mut commands: Commands,
) {
    for (entity, task, open, agent) in &tasks {
        let Some(anchor) = agent.active_anchor else {
            continue;
        };
        let transition = transitions
            .get(task.stack)
            .ok()
            .filter(|_| {
                VmuxRoute::try_from(task.url.as_str())
                    .ok()
                    .is_some_and(|route| {
                        route.as_ref().host_str() == Some("sessions")
                            && Vec::<&str>::from(&route).get(1).is_none()
                    })
            })
            .map(|t| t.webview);
        let (url, title) = if open.setup {
            let args = [("agent", TranslationValue::String(&agent.agent_name))];
            (
                String::from(SessionRouteUrl(&Route::Setup, "vmux")),
                translate_with("onboarding-setup-agent", &args),
            )
        } else {
            (
                String::from(SessionRouteUrl(&Route::Session(open.id.clone()), "vmux")),
                agent.session_name.clone(),
            )
        };
        commands.trigger(AcquireSessionSurface {
            stack: task.stack,
            navigation: task.id,
            transition_webview: transition,
            url,
            title,
            icon: agent.icon.clone().map(PageIcon::from).unwrap_or_default(),
            session: open.session,
            anchor,
            setup: open.setup,
        });
        commands
            .entity(entity)
            .remove::<(
                ResolvedSessionOpen,
                ResolvedSessionCwd,
                ResolvedSessionAgent,
            )>()
            .insert(PageOpenHandled);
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
    tasks: Populated<
        (
            Entity,
            &PageOpenTask,
            &ResolvedSessionOpen,
            &ResolvedSessionCwd,
            &ResolvedSessionAgent,
        ),
        ReadyPageOpen,
    >,
    transitions: Query<&StartInlineTransition>,
    pending: Query<(&PendingPrompt, Option<&PendingPromptAttachments>)>,
    children: Query<&Children>,
    setup_views: Query<(), With<SetupView>>,
    mut commands: Commands,
) {
    for (entity, task, open, default_cwd, agent) in &tasks {
        if agent.active_anchor.is_some() {
            continue;
        }
        let cwd = if agent.stored_cwd.as_os_str().is_empty() {
            default_cwd.0.clone()
        } else {
            agent.stored_cwd.clone()
        };
        let (text, attachments) = match pending.get(task.stack) {
            Ok((p, a)) => (
                Some(p.0.clone()),
                a.map(|a| a.0.clone()).unwrap_or_default(),
            ),
            Err(_) => (None, Vec::new()),
        };
        commands
            .entity(task.stack)
            .remove::<(PendingPrompt, PendingPromptAttachments)>();
        let prompt = DeferredAttachmentPrompt { text, attachments };
        let operation = commands
            .spawn((
                AcpAgentAttachment::from((
                    (open.session, task.stack),
                    agent.agent_id.clone(),
                    agent.session_name.clone(),
                    agent.agent_name.clone(),
                    open.id.0.clone(),
                    cwd,
                    agent.icon.clone(),
                    agent.resume.clone(),
                )),
                PageNavigation(task.id),
                prompt,
                EntityTarget::<PageOpenTask>::new(entity),
            ))
            .id();
        let transition_webview = transitions
            .get(task.stack)
            .ok()
            .map(|transition| transition.webview)
            .filter(|_| {
                VmuxRoute::try_from(task.url.as_str())
                    .ok()
                    .is_some_and(|route| {
                        route.as_ref().host_str() == Some("sessions")
                            && Vec::<&str>::from(&route).get(1).is_none()
                    })
            });
        let target_webview = if open.setup {
            transition_webview.or_else(|| {
                children
                    .get(task.stack)
                    .ok()?
                    .iter()
                    .find(|child| setup_views.contains(*child))
            })
        } else {
            transition_webview
        };
        if let Some(webview) = target_webview {
            commands
                .entity(operation)
                .insert(EntityTarget::<SessionView>::new(webview));
        }
        commands
            .entity(entity)
            .remove::<(
                ResolvedSessionOpen,
                ResolvedSessionCwd,
                ResolvedSessionAgent,
            )>()
            .insert(PageOpenDeferred);
    }
}

#[cfg(test)]
mod tests {
    use vmux_api::protocol::AgentAttachment;
    use vmux_contract::layout::tab::TabDirDecided;
    use vmux_contract::session::AgentId;
    use vmux_contract::space::SpaceWorkspaces;
    use vmux_contract::{PendingPrompt, PendingPromptAttachments};

    use super::*;
    use crate::host::attachment::DeferredAttachmentPrompt;
    use crate::host::navigation::resolve::ResolvePlugin;

    #[test]
    fn deferred_attachment_owns_the_initial_prompt() {
        let mut app = App::new();
        app.insert_resource(bevy_time::Time::<()>::default())
            .configure_sets(
                Update,
                (OpenPhase::Static, OpenPhase::Resolve, OpenPhase::Session).chain(),
            )
            .add_plugins((ResolvePlugin, OpenPlugin));
        app.world_mut().spawn(SpaceWorkspaces::default());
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
        let attachment = AgentAttachment {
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
            AgentId("claude-acp".into()),
        ));
        let tab = app
            .world_mut()
            .spawn((
                Tab {
                    startup_dir: Some("/tmp".into()),
                    ..Default::default()
                },
                TabDirDecided,
            ))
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
            url: String::from(SessionRouteUrl(
                &Route::Session(SessionId("s1".into())),
                "vmux",
            )),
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
