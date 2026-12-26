use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::launcher::StartInlineTransition;
use vmux_ecs::profile::Projects;
use vmux_ecs::session::event::ChatRetrySession;
use vmux_ecs::session::surface::{SessionManagerView, SessionView};
use vmux_ecs::session::{Route, Session, SessionId};
use vmux_ecs::store::PageRestore;
use vmux_ecs::terminal::TerminalLaunch;
use vmux_ecs::{
    EntityTarget, PageOpenDeferred, PageOpenError, PageOpenHandled, PageOpenTask, PendingPrompt,
    PendingPromptAttachments, UiEvent,
};

use super::transition::{
    AwaitingAgentTransitionPaint, InlineTransitionSnapshot, TransitionProjection,
};
use super::{
    NavigationPhase, PendingPageOpen, PreparingAgentChatView, ReadyPageOpen, TabWorkspacePrep,
};
use crate::host::page_opener::{
    AgentPageOpenWorkspace, PageOpenCompletion, PageOpener, RetryRequested,
};

pub(super) struct OpenPlugin;

impl bevy_app::prelude::Plugin for OpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(retry)
            .add_systems(Update, release.in_set(NavigationPhase::Release))
            .add_systems(Update, prepare.in_set(NavigationPhase::Prepare))
            .add_systems(Update, open.in_set(NavigationPhase::Open));
    }
}

fn retry(
    trigger: On<UiEvent<ChatRetrySession>>,
    views: Query<&ChildOf, With<SessionView>>,
    targets: Query<(
        &EntityTarget<Session>,
        Has<vmux_ecs::session::surface::SetupTarget>,
    )>,
    setup_views: Query<(), With<vmux_ecs::session::surface::SetupView>>,
    sessions: Query<&SessionId, With<Session>>,
    mut opens: MessageWriter<vmux_ecs::PageOpenRequest>,
    mut preferences: MessageWriter<vmux_ecs::session::preferences::RetryPreferences>,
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
        vmux_ecs::session::preferences::Kind::Models,
        vmux_ecs::session::preferences::Kind::Modes,
    ] {
        preferences.write(vmux_ecs::session::preferences::RetryPreferences { kind });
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
            Route::Setup.url()
        } else {
            Route::Session(id.clone()).url()
        },
        request_id: None,
    });
}

fn prepare(
    tasks: Query<(Entity, &PageOpenTask), PendingPageOpen>,
    transitions: Query<&StartInlineTransition>,
    preparing_views: Query<(Entity, &ChildOf), With<PreparingAgentChatView>>,
    manager_views: Query<(Entity, &ChildOf), With<SessionManagerView>>,
    mut projection: TransitionProjection,
    mut workspaces: TabWorkspacePrep,
    wake: Option<Res<vmux_ecs::JobWake>>,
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
            projection.start_transition(&route, task, view, wake.as_deref());
            preparing_by_stack.insert(task.stack, view);
            opened_stacks.insert(task.stack);
        }
        if opened_stacks.contains(&task.stack) {
            projection
                .commands
                .entity(task_entity)
                .insert((PageOpenDeferred, AwaitingAgentTransitionPaint));
            continue;
        }
        if matches!(route, Route::Manager | Route::Provider { .. }) {
            continue;
        }
        workspaces.prepare_task(task_entity, task, &mut projection.commands);
    }
}

fn release(waiting: Query<Entity, With<AwaitingAgentTransitionPaint>>, mut commands: Commands) {
    for entity in &waiting {
        commands
            .entity(entity)
            .remove::<(PageOpenDeferred, AwaitingAgentTransitionPaint)>();
    }
}

fn open(
    mut open_q: ParamSet<(
        Query<(Entity, &PageOpenTask, Has<PageRestore>), ReadyPageOpen>,
        Query<(&PendingPrompt, Option<&PendingPromptAttachments>)>,
    )>,
    workspace: AgentPageOpenWorkspace,
    mut opener: PageOpener,
    transitions: Query<&StartInlineTransition>,
    launches: Query<&TerminalLaunch>,
    projects: Projects,
    navigations: Query<&vmux_ecs::PageNavigation>,
) {
    let tasks: Vec<(Entity, PageOpenTask, bool)> = open_q
        .p0()
        .iter()
        .map(|(entity, task, restoring)| (entity, task.clone(), restoring))
        .collect();
    for (entity, task, restoring) in tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| vmux_ecs::PageNavigationOps(*navigation).matches(task.id))
        {
            continue;
        }
        let Some(route) = Route::parse(&task.url) else {
            continue;
        };
        if opener.waiting_for_installed(&task) {
            continue;
        }
        let default_cwd =
            match opener.default_cwd(&task, restoring, &route, &workspace, &launches, &projects) {
                Ok(cwd) => cwd,
                Err(message) => {
                    opener
                        .commands
                        .entity(entity)
                        .insert(PageOpenError { message });
                    continue;
                }
            };
        let (initial_prompt, initial_attachments) = open_q
            .p1()
            .get(task.stack)
            .map(|(prompt, attachments)| {
                (
                    Some(prompt.0.clone()),
                    attachments
                        .map(|attachments| attachments.0.clone())
                        .unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        let transition_webview = transitions
            .get(task.stack)
            .ok()
            .map(|transition| transition.webview)
            .filter(|_| {
                vmux_api::VmuxRoute::parse(&task.url)
                    .is_some_and(|route| route.supports_inline_transition())
            });
        match opener.apply(
            entity,
            &task,
            initial_prompt,
            initial_attachments,
            transition_webview,
            &default_cwd,
        ) {
            Ok(completion) => match completion {
                PageOpenCompletion::Complete => {
                    opener.commands.entity(entity).insert(PageOpenHandled);
                    if let Some(webview) = transition_webview {
                        opener
                            .commands
                            .entity(webview)
                            .remove::<(PreparingAgentChatView, InlineTransitionSnapshot)>();
                    }
                    opener
                        .commands
                        .entity(task.stack)
                        .remove::<StartInlineTransition>();
                }
                PageOpenCompletion::PendingAttachment => {
                    opener.commands.entity(entity).insert(PageOpenDeferred);
                }
            },
            Err(message) => {
                opener
                    .commands
                    .entity(entity)
                    .insert(PageOpenError { message });
            }
        }
    }
}
