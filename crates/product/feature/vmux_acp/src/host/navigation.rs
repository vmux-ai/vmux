use std::path::Path;

use crate::AgentSettings;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::agent::SwapStackSession;
use vmux_contract::launcher::{StartInlineTransition, StartInlineTransitionView};
use vmux_contract::layout::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree};
use vmux_contract::session::event::ChatRetrySession;
use vmux_contract::session::state::{ChatUiState, SessionDetailUiState};
use vmux_contract::session::surface::{ImportedConversation, SessionManagerView, SessionView};
use vmux_contract::session::{AgentId, Cleanup, PromptQueue, Route, Session, SessionId};
use vmux_contract::space::RepositoryNeedsWorktree;
use vmux_contract::{PageOpenDeferred, PageOpenError, PageOpenHandled};
use vmux_ecs::{
    Cwd, EntityTarget, PageMetadata, PageOpenSet, UiIpcEventPlugin, UiState, UiStateWriter,
};

pub(super) use self::transition::InlineTransitionSnapshot;
use super::acp::registry::RegistryAgent;
use super::attach::AcpAgentAttachment;
use crate::AcpSessionId;
use crate::host::acp::{AcpLaunchStarted, AcpSpawnQueued};
use crate::host::runtime::AcpSessionConfigState;
use crate::host::toast::ErrorSurfaced;

mod open;
mod resolve;
mod surface;
mod transition;

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);
type ReadyPageOpen = (
    Without<PageOpenHandled>,
    Without<PageOpenError>,
    Without<PageOpenDeferred>,
);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum NavigationPhase {
    Checks,
    Release,
    Discard,
    Prepare,
    Open,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum OpenPhase {
    Static,
    Resolve,
    Session,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SwapSet;

pub(super) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<vmux_git::Runtime>()
            .add_message::<vmux_contract::session::preferences::RetryPreferences>()
            .add_observer(cleanup)
            .add_plugins((
                UiIpcEventPlugin::<(ChatRetrySession,)>::default(),
                resolve::ResolvePlugin,
                open::OpenPlugin,
            ))
            .add_systems(Update, swap.in_set(SwapSet))
            .configure_sets(
                Update,
                (
                    NavigationPhase::Checks,
                    NavigationPhase::Release,
                    NavigationPhase::Discard,
                    NavigationPhase::Prepare,
                    NavigationPhase::Open,
                )
                    .chain()
                    .in_set(PageOpenSet::HandleKnownPages)
                    .after(super::acp::installed::InstalledSet)
                    .after(vmux_ecs::LayoutSet::PrewarmPageOpen),
            )
            .configure_sets(
                Update,
                (OpenPhase::Static, OpenPhase::Resolve, OpenPhase::Session)
                    .chain()
                    .in_set(NavigationPhase::Open),
            )
            .add_systems(
                Update,
                (poll_workspace_checks, start_workspace_checks)
                    .chain()
                    .in_set(NavigationPhase::Checks),
            )
            .add_systems(
                Update,
                discard_stale_inline_transitions.in_set(NavigationPhase::Discard),
            )
            .add_systems(
                Update,
                discard_stale_inline_transitions.after(PageOpenSet::Respond),
            );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct PreparingAgentChatView;

#[derive(Component, Clone)]
#[component(storage = "SparseSet")]
struct PendingWorkspaceCheck {
    tab: Entity,
    project_dir: String,
    startup_dir: Option<String>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct WorkspaceCheckTask(vmux_git::GitTask<bool>);

fn start_workspace_checks(
    requests: Query<(Entity, &PendingWorkspaceCheck), Without<WorkspaceCheckTask>>,
    runtime: Res<vmux_git::Runtime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, request) in &requests {
        let worker_request = request.clone();
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.clone(), move || {
                let linked = worker_request
                    .startup_dir
                    .as_deref()
                    .map(Path::new)
                    .and_then(|path| path.canonicalize().ok())
                    .as_deref()
                    .is_some_and(vmux_git::worktree::CheckoutInfo::is_linked);
                !linked
                    && vmux_git::worktree::CheckoutInfo::try_from(Path::new(
                        &worker_request.project_dir,
                    ))
                    .is_ok()
            })
            .ok()
        else {
            break;
        };
        commands.entity(entity).insert(WorkspaceCheckTask(task));
    }
}

fn poll_workspace_checks(
    mut tasks: Populated<(Entity, &PendingWorkspaceCheck, &mut WorkspaceCheckTask)>,
    tabs: Query<(&Tab, &TabWorkspace, Has<TabWorktree>)>,
    mut commands: Commands,
) {
    for (entity, check_request, mut task) in &mut tasks {
        let Some(output) = task.0.poll() else {
            continue;
        };
        let current = tabs
            .get(check_request.tab)
            .is_ok_and(|(tab, workspace, worktree)| {
                !worktree
                    && workspace.project_dir == check_request.project_dir
                    && tab.startup_dir == check_request.startup_dir
            });
        let mut request = commands.entity(entity);
        request.remove::<(PendingWorkspaceCheck, WorkspaceCheckTask, PageOpenDeferred)>();
        if !current {
            continue;
        }
        let needs_worktree = output.unwrap_or(false);
        let mut tab = commands.entity(check_request.tab);
        tab.insert(TabDirDecided);
        if needs_worktree {
            tab.insert(RepositoryNeedsWorktree);
        } else {
            tab.remove::<RepositoryNeedsWorktree>();
        }
    }
}

fn discard_stale_inline_transitions(
    transitions: Populated<(Entity, &StartInlineTransition)>,
    navigations: Query<&vmux_contract::PageNavigation>,
    snapshots: Query<&InlineTransitionSnapshot>,
    mut chat_states: UiStateWriter<ChatUiState>,
    mut detail_states: UiStateWriter<SessionDetailUiState>,
    mut commands: Commands,
) {
    for (stack, transition) in &transitions {
        let Some(navigation) = transition.navigation else {
            continue;
        };
        if navigations
            .get(stack)
            .is_ok_and(|current| current.0 == navigation)
        {
            continue;
        }
        commands.entity(stack).remove::<StartInlineTransition>();
        let Ok(snapshot) = snapshots.get(transition.webview) else {
            if let Ok(mut view) = commands.get_entity(transition.webview) {
                view.remove::<(PreparingAgentChatView, StartInlineTransitionView)>();
            }
            continue;
        };
        let snapshot = snapshot.clone();
        match snapshot.chat_state.clone() {
            Some(state) => {
                chat_states.restore(transition.webview, snapshot.metadata.as_ref(), state)
            }
            None => {
                commands
                    .entity(transition.webview)
                    .remove::<UiState<ChatUiState>>();
            }
        }
        match snapshot.detail_state.clone() {
            Some(state) => {
                detail_states.restore(transition.webview, snapshot.metadata.as_ref(), state)
            }
            None => {
                commands
                    .entity(transition.webview)
                    .remove::<UiState<SessionDetailUiState>>();
            }
        }
        let mut entity = commands.entity(transition.webview);
        match snapshot.metadata.clone() {
            Some(metadata) => {
                entity.insert(metadata);
            }
            None => {
                entity.remove::<PageMetadata>();
            }
        }
        if snapshot.session_view {
            entity.insert(SessionView);
        } else {
            entity.remove::<SessionView>();
        }
        if snapshot.session_manager_view {
            entity.insert(SessionManagerView);
        } else {
            entity.remove::<SessionManagerView>();
        }
        if snapshot.transition_view {
            entity.insert(StartInlineTransitionView);
        } else {
            entity.remove::<StartInlineTransitionView>();
        }
        if snapshot.hosts_launcher {
            entity.insert(vmux_contract::launcher::HostsLauncher);
        } else {
            entity.remove::<vmux_contract::launcher::HostsLauncher>();
        }
        if snapshot.page_ready {
            entity.insert(vmux_ecs::page::PageReady);
        } else {
            entity.remove::<vmux_ecs::page::PageReady>();
        }
        entity.remove::<(PreparingAgentChatView, InlineTransitionSnapshot)>();
    }
}

fn swap(
    mut reader: PopulatedMessageReader<SwapStackSession>,
    settings: Query<&AgentSettings>,
    registry_agents: Query<&RegistryAgent>,
    targets: Query<&EntityTarget<Session>>,
    sessions: Query<(&SessionId, &Name, &Cwd), With<Session>>,
    mut commands: Commands,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    for ev in reader.read() {
        let id = ev.target_agent.as_str();
        let registry_agent = registry_agents.iter().find(|agent| agent.id == id);
        if !settings.acp.iter().any(|cfg| cfg.id == id) && registry_agent.is_none() {
            tracing::warn!("swap: ACP agent unavailable for '{id}'");
            continue;
        };
        let Ok(target) = targets.get(ev.stack) else {
            tracing::warn!("swap: stack has no Session target");
            continue;
        };
        let session_entity = vmux_ecs::EntityTargetOps(*target).entity();
        let Ok((session_id, session_name, cwd)) = sessions.get(session_entity) else {
            tracing::warn!("swap: Session target is unavailable");
            continue;
        };
        let imported = ev.handoff.as_ref().map(|handoff| {
            (
                ImportedConversation {
                    source_agent: handoff.source_agent.clone(),
                    source_sid: handoff.source_sid.clone(),
                    truncated: handoff.truncated,
                    first_prompt: None,
                },
                handoff.messages.clone(),
                super::handoff::PendingHandoff {
                    context: handoff.context.clone(),
                    sent: false,
                },
            )
        });

        commands.entity(session_entity).remove::<(
            AcpSessionId,
            vmux_ecs::ProcessAnchor,
            AcpLaunchStarted,
            AcpSpawnQueued,
            AcpSessionConfigState,
            ErrorSurfaced,
            vmux_contract::session::RunState,
            vmux_contract::session::AgentTurnMeta,
            ImportedConversation,
            super::handoff::HandoffSaved,
            super::handoff::PendingHandoff,
            vmux_contract::agent::AgentSessionRoot,
            vmux_contract::team::Agent,
            vmux_contract::team::Profile,
        )>();
        let cwd = if ev.cwd.as_os_str().is_empty() {
            cwd.0.clone()
        } else {
            ev.cwd.clone()
        };
        commands
            .entity(session_entity)
            .insert((AgentId(id.to_string()), Cwd(cwd.clone())));
        let cfg = settings.acp.iter().find(|cfg| cfg.id == id);
        let icon = registry_agent.and_then(|agent| agent.icon.clone());
        let agent_name = registry_agent
            .map(|agent| agent.name.trim())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                let name = cfg?.name.trim();
                (!name.is_empty()).then_some(name)
            })
            .unwrap_or(id)
            .to_string();
        let navigation = vmux_ecs::PageOpenId::new();
        commands
            .entity(ev.stack)
            .insert(vmux_contract::PageNavigation(navigation));
        commands.spawn((
            AcpAgentAttachment::from((
                (session_entity, ev.stack),
                id.to_string(),
                session_name.as_str().to_string(),
                agent_name,
                session_id.0.clone(),
                cwd,
                icon,
                None,
            )),
            vmux_contract::PageNavigation(navigation),
        ));
        if let Some((imported, messages, pending)) = imported {
            commands.entity(session_entity).insert((imported, pending));
            for event in
                vmux_contract::session::surface::HandoffEventBatch::from((session_entity, messages))
                    .0
            {
                commands.spawn(event);
            }
        }
    }
}

fn cleanup(
    trigger: On<Cleanup>,
    stacks: Query<(Entity, &EntityTarget<Session>)>,
    mut opens: MessageWriter<vmux_ecs::PageOpenRequest>,
    mut commands: Commands,
) {
    let session = trigger.event_target();
    commands.entity(session).remove::<(
        AcpSessionId,
        vmux_ecs::ProcessAnchor,
        AcpLaunchStarted,
        AcpSpawnQueued,
        AcpSessionConfigState,
        ErrorSurfaced,
        vmux_contract::session::RunState,
        vmux_contract::session::AgentTurnMeta,
        ImportedConversation,
        super::handoff::HandoffSaved,
        super::handoff::PendingHandoff,
        vmux_contract::agent::AgentSessionRoot,
        vmux_contract::team::Agent,
        vmux_contract::team::Profile,
        PromptQueue,
    )>();
    for (stack, target) in &stacks {
        if vmux_ecs::EntityTargetOps(*target).entity() == session {
            opens.write(vmux_ecs::PageOpenRequest {
                target: vmux_ecs::PageOpenTarget::Stack(stack),
                url: Route::Manager.url("vmux"),
                request_id: None,
            });
        }
    }
}

#[cfg(test)]
mod tests;
