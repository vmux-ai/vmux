use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::launcher::StartInlineTransition;
use vmux_contract::layout::space::{FocusedSpace, SpaceHierarchy};
use vmux_contract::layout::tab::{
    Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable,
};
use vmux_contract::session::surface::{SessionManagerView, SetupTarget};
use vmux_contract::session::{
    AgentId, ProviderKind, ProviderSessionId, Route, Session, SessionId, Transcripts,
};
use vmux_contract::space::{RepositoryNeedsWorktree, SpaceWorkspaces, WorkspaceCwd};
use vmux_contract::store::PageRestore;
use vmux_contract::terminal::TerminalLaunch;
use vmux_contract::{
    GlobalStartupDir, PageNavigation, PageOpenDeferred, PageOpenError, PageOpenTask,
};
use vmux_ecs::{Cwd, EntityTarget, ProcessAnchor, ProcessId};
use vmux_git::worktree::{
    PageOpenWaitForWorktree, TabWorktreeCurrent, TabWorktreePending, TabWorktreeReady,
};
use vmux_profile::{ProjectsRootFilter, ProjectsRootQuery};

use super::transition::{AwaitingAgentTransitionPaint, BeginInlineTransition};
use super::{
    NavigationPhase, OpenPhase, PendingPageOpen, PendingWorkspaceCheck, PreparingAgentChatView,
    ReadyPageOpen, WorkspaceCheckTask,
};
use crate::host::acp::installed::{Checked, InstalledAgent};
use crate::host::acp::registry::RegistryAgent;
use crate::host::attachment::AcpResume;
use crate::host::page_opener::RetryRequested;
use crate::{AcpSessionId, AgentSettings};

pub(super) struct ResolvePlugin;

impl Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (prepare_transitions, prepare_workspaces)
                .chain()
                .in_set(NavigationPhase::Prepare),
        )
        .add_systems(
            Update,
            (match_session_route, select_session_cwd, select_session)
                .chain()
                .in_set(OpenPhase::Resolve),
        );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ResolvedSessionOpen {
    pub(super) session: Entity,
    pub(super) id: SessionId,
    pub(super) setup: bool,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ResolvedSessionCwd(pub(super) PathBuf);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ResolvedSessionAgent {
    pub(super) agent_id: String,
    pub(super) agent_name: String,
    pub(super) session_name: String,
    pub(super) stored_cwd: PathBuf,
    pub(super) icon: Option<String>,
    pub(super) resume: Option<String>,
    pub(super) has_history: bool,
    pub(super) active_anchor: Option<ProcessId>,
}

fn prepare_transitions(
    tasks: Query<(Entity, &PageOpenTask), PendingPageOpen>,
    transitions: Query<&StartInlineTransition>,
    preparing_views: Query<(Entity, &ChildOf), With<PreparingAgentChatView>>,
    manager_views: Query<(Entity, &ChildOf), With<SessionManagerView>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut preparing_by_stack: HashMap<Entity, Entity> = preparing_views
        .iter()
        .map(|(entity, child_of)| (child_of.parent(), entity))
        .collect();
    let manager_by_stack = manager_views
        .iter()
        .map(|(entity, child_of)| (child_of.parent(), entity))
        .collect::<HashMap<_, _>>();
    let mut opened_stacks = HashSet::new();
    for (task_entity, task) in &tasks {
        let Some(route) = Route::try_from(task.url.as_str()).ok() else {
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
        }
    }
}

fn prepare_workspaces(
    tasks: Query<
        (Entity, &PageOpenTask),
        (
            PendingPageOpen,
            Without<PageOpenDeferred>,
            Without<PendingWorkspaceCheck>,
            Without<WorkspaceCheckTask>,
        ),
    >,
    child_of: Query<&ChildOf>,
    space_hierarchy: SpaceHierarchy,
    mut tabs: Query<(
        &mut Tab,
        Option<&TabWorkspace>,
        Option<&TabWorktree>,
        Option<&TabWorktreeReady>,
        Option<&TabDirDecided>,
        Has<TabWorktreePending>,
    )>,
    space_workspaces: Query<&SpaceWorkspaces>,
    global_startup_dir: Query<&GlobalStartupDir>,
    active_space: FocusedSpace,
    mut commands: Commands,
) {
    let (ws, global) = (
        space_workspaces.iter().next(),
        global_startup_dir.iter().next(),
    );
    let valid_tab = |dir: Option<&str>| {
        WorkspaceCwd::try_from(dir)
            .ok()
            .and_then(Option::<PathBuf>::from)
            .is_some()
    };
    for (task_entity, task) in &tasks {
        let Some(Route::Session(_)) = Route::try_from(task.url.as_str()).ok() else {
            continue;
        };
        let mut tab_entity = task.stack;
        while !tabs.contains(tab_entity) {
            let Ok(parent) = child_of.get(tab_entity) else {
                break;
            };
            tab_entity = parent.parent();
        }
        let Ok((mut tab, workspace, metadata, ready, decided, pending)) = tabs.get_mut(tab_entity)
        else {
            continue;
        };
        if pending {
            commands.entity(task_entity).insert((
                PageOpenDeferred,
                PageOpenWaitForWorktree { tab: tab_entity },
            ));
            continue;
        }
        let has_workspace = workspace.is_some();
        let workspace = workspace.cloned().unwrap_or_else(|| {
            let project_dir = metadata
                .map(|m| m.repo_root.clone())
                .filter(|p| !p.is_empty())
                .or_else(|| tab.startup_dir.clone())
                .or_else(|| {
                    let id = space_hierarchy
                        .id(task.stack)
                        .or_else(|| active_space.id().map(str::to_string))?;
                    Some(
                        Option::<PathBuf>::from(WorkspaceCwd::from((ws, global, id.as_str())))?
                            .to_string_lossy()
                            .into_owned(),
                    )
                })
                .unwrap_or_default();
            TabWorkspace { project_dir }
        });
        if workspace.project_dir.is_empty() {
            continue;
        }
        if metadata.is_none()
            && !valid_tab(tab.startup_dir.as_deref())
            && !valid_tab(Some(&workspace.project_dir))
        {
            tab.startup_dir = None;
            commands.entity(tab_entity).remove::<(
                TabWorkspace,
                TabDirDecided,
                TabWorktreeUnavailable,
                RepositoryNeedsWorktree,
            )>();
            continue;
        }
        let mut tab_commands = commands.entity(tab_entity);
        if !has_workspace {
            tab_commands.insert(workspace.clone());
        }
        if let Some(metadata) = metadata {
            tab_commands.remove::<RepositoryNeedsWorktree>();
            if ready.is_some_and(|r| {
                TabWorktreeCurrent::from((r, tab.startup_dir.as_deref(), &workspace, metadata)).0
            }) {
                tab_commands.remove::<TabWorktreeUnavailable>();
                continue;
            }
            tab_commands
                .remove::<(TabWorktreeReady, TabWorktreeUnavailable)>()
                .insert(TabWorktreePending);
            commands.entity(task_entity).insert((
                PageOpenDeferred,
                PageOpenWaitForWorktree { tab: tab_entity },
            ));
        } else if decided.is_none() {
            commands.entity(task_entity).insert((
                PageOpenDeferred,
                PendingWorkspaceCheck {
                    tab: tab_entity,
                    project_dir: workspace.project_dir,
                    startup_dir: tab.startup_dir.clone(),
                },
            ));
        }
    }
}

fn match_session_route(
    tasks: Query<(Entity, &PageOpenTask), (ReadyPageOpen, Without<ResolvedSessionOpen>)>,
    navigations: Query<&PageNavigation>,
    settings: Query<&AgentSettings>,
    registry: Query<Has<Checked>, With<RegistryAgent>>,
    setup_targets: Query<&EntityTarget<Session>, With<SetupTarget>>,
    sessions: Query<(Entity, &SessionId, Option<&AgentId>), With<Session>>,
    mut commands: Commands,
) {
    let settings_empty = settings.iter().next().is_none_or(|s| s.acp.is_empty());
    let catalog_pending = registry.iter().any(|checked| !checked);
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
        let waiting = settings_empty
            && catalog_pending
            && matches!(&route, Route::Session(id) if sessions.iter().any(|(_, c, a)| c == id && a.is_none()));
        if waiting {
            continue;
        }
        let (id, setup) = match &route {
            Route::Session(id) => (id.clone(), false),
            Route::Setup => {
                let Ok(target) = setup_targets.get(task.stack) else {
                    continue;
                };
                let Ok((_, id, _)) = sessions.get(Entity::from(*target)) else {
                    continue;
                };
                (id.clone(), true)
            }
            Route::Manager | Route::Provider { .. } => continue,
        };
        let Some((session, _, _)) = sessions.iter().find(|(_, c, _)| *c == &id) else {
            commands.entity(entity).insert(PageOpenError {
                message: format!("Session '{}' was not found", id.0),
            });
            continue;
        };
        commands
            .entity(entity)
            .insert(ResolvedSessionOpen { session, id, setup });
    }
}

fn select_session_cwd(
    tasks: Query<
        (
            Entity,
            &PageOpenTask,
            Has<PageRestore>,
            &ResolvedSessionOpen,
        ),
        (ReadyPageOpen, Without<ResolvedSessionCwd>),
    >,
    active_space: FocusedSpace,
    hierarchy: SpaceHierarchy,
    space_workspaces: Query<&SpaceWorkspaces>,
    global_startup_dir: Query<&GlobalStartupDir>,
    nodes: Query<(Option<&Tab>, Option<&ChildOf>, Option<&TerminalLaunch>)>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    mut commands: Commands,
) {
    let (ws, global) = (
        space_workspaces.iter().next(),
        global_startup_dir.iter().next(),
    );
    for (entity, task, restoring, open) in &tasks {
        let resolved: Result<PathBuf, String> = if open.setup {
            Ok(PathBuf::new())
        } else if restoring && let Ok((_, _, Some(launch))) = nodes.get(task.stack) {
            Ok(PathBuf::from(&launch.cwd))
        } else {
            let mut current = task.stack;
            let tab_dir = loop {
                let Ok((tab, parent, _)) = nodes.get(current) else {
                    break None;
                };
                if let Some(tab) = tab {
                    break tab.startup_dir.as_deref();
                }
                let Some(parent) = parent else {
                    break None;
                };
                current = parent.parent();
            };
            match WorkspaceCwd::try_from(tab_dir).map(Option::<PathBuf>::from) {
                Err(error) => Err(error.to_string()),
                Ok(Some(path)) => Ok(path),
                Ok(None) => {
                    let startup = hierarchy
                        .id(task.stack)
                        .or_else(|| active_space.id().map(str::to_string))
                        .and_then(|space_id| {
                            Option::<PathBuf>::from(WorkspaceCwd::from((
                                ws,
                                global,
                                space_id.as_str(),
                            )))
                        });
                    match startup {
                        Some(path) => Ok(path),
                        None => projects
                            .single()
                            .map_err(vmux_profile::ProjectsRootError::from)
                            .and_then(|item| item.path())
                            .map(Path::to_path_buf)
                            .map_err(|e| e.to_string()),
                    }
                }
            }
        };
        match resolved {
            Ok(cwd) => {
                commands.entity(entity).insert(ResolvedSessionCwd(cwd));
            }
            Err(message) => {
                commands
                    .entity(entity)
                    .remove::<ResolvedSessionOpen>()
                    .insert(PageOpenError { message });
            }
        }
    }
}

fn select_session(
    tasks: Query<
        (Entity, &ResolvedSessionOpen),
        (
            ReadyPageOpen,
            With<ResolvedSessionCwd>,
            Without<ResolvedSessionAgent>,
        ),
    >,
    sessions: Query<
        (
            &Name,
            &Cwd,
            Option<&AgentId>,
            Option<&AcpSessionId>,
            Option<&ProcessAnchor>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
            Has<RetryRequested>,
        ),
        With<Session>,
    >,
    settings: Query<&AgentSettings>,
    registry: Query<(&RegistryAgent, Has<InstalledAgent>)>,
    transcripts: Transcripts,
    mut commands: Commands,
) {
    let settings = settings.iter().next();
    for (entity, open) in &tasks {
        let Ok((name, cwd, selected, resume, active, kind, psid, retry)) =
            sessions.get(open.session)
        else {
            commands
                .entity(entity)
                .remove::<(ResolvedSessionOpen, ResolvedSessionCwd)>()
                .insert(PageOpenError {
                    message: format!("Session '{}' was not found", open.id.0),
                });
            continue;
        };
        let installed_id = registry
            .iter()
            .find_map(|(agent, installed)| installed.then(|| agent.id.clone()));
        let agent_id = selected
            .map(|a| a.0.clone())
            .or_else(|| settings.and_then(|s| s.acp.first().map(|c| c.id.clone())))
            .or(installed_id);
        let Some(agent_id) = agent_id else {
            commands
                .entity(entity)
                .remove::<(ResolvedSessionOpen, ResolvedSessionCwd)>()
                .insert(PageOpenError {
                    message: "no ACP agent is configured or installed".to_string(),
                });
            continue;
        };
        let config = settings.and_then(|s| s.acp.iter().find(|c| c.id == agent_id));
        let registry_agent = registry
            .iter()
            .find_map(|(agent, _)| (agent.id == agent_id).then_some(agent));
        if config.is_none() && registry_agent.is_none() {
            commands
                .entity(entity)
                .remove::<(ResolvedSessionOpen, ResolvedSessionCwd)>()
                .insert(PageOpenError {
                    message: format!("ACP agent unavailable for '{agent_id}'"),
                });
            continue;
        }
        let has_history = transcripts.read(open.session, |t| !t.messages.is_empty());
        let resume = AcpResume::from((
            agent_id.as_str(),
            resume.map(|v| v.0.clone()),
            has_history,
            kind.zip(psid),
        ))
        .0;
        let agent_name = registry_agent
            .map(|agent| agent.name.trim())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                let name = config?.name.trim();
                (!name.is_empty()).then_some(name)
            })
            .unwrap_or(agent_id.as_str())
            .to_string();
        let icon = registry_agent.and_then(|agent| agent.icon.clone());
        commands.entity(entity).insert(ResolvedSessionAgent {
            agent_id,
            agent_name,
            session_name: name.as_str().to_string(),
            stored_cwd: cwd.0.clone(),
            icon,
            resume,
            has_history,
            active_anchor: active.filter(|_| !retry).map(|anchor| anchor.0),
        });
    }
}
