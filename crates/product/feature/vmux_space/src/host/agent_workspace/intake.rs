use std::path::Path;

use crate::settings::SpaceConfigRead;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::AgentCommandResult;
use vmux_contract::agent::AgentRequestGate;
use vmux_contract::layout::space::FocusedSpace;
use vmux_contract::session::surface::USER_CHOICE_REQUESTED;
use vmux_git::worktree::CheckoutInfo;
use vmux_git::worktree::WorktreeName;

use super::super::cwd::WorkspaceCwd;
use super::super::workspace::{
    AgentWorkspacePicker, AgentWorkspaceState, ExistingWorktreeCandidates, PendingWorkspacePicker,
};
use super::{
    Actors, BranchIntent, CandidateIntent, ChoiceInput, CreateInput, CreateIntent, IntakeSet,
    NamedInput, PendingDirectory, PlainReply, PrepareInput, WorkspaceOutcome,
};

pub(super) struct WorkspaceIntakePlugin;

impl Plugin for WorkspaceIntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (choose, prepare, prepare_candidate, create, named)
                .chain()
                .in_set(IntakeSet),
        );
    }
}

fn choose(
    requests: Query<(Entity, &AgentRequestGate, &ChoiceInput)>,
    actors: Actors,
    picker: AgentWorkspacePicker,
    mut commands: Commands,
) {
    let mut pending = picker.pending_tabs();
    for (operation, gate, input) in &requests {
        if !gate.active {
            continue;
        }
        let (agent, tab) = match actors.resolve(input.0.anchor) {
            Ok(target) => target,
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)))
                    .remove::<ChoiceInput>();
                continue;
            }
        };
        let Some(session) = picker.session(agent, &actors.parents) else {
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(AgentCommandResult::Error(
                    "agent session not found".into(),
                )))
                .remove::<ChoiceInput>();
            continue;
        };
        let result = if picker.choice_pending(agent) {
            AgentCommandResult::Text(USER_CHOICE_REQUESTED.into())
        } else if !pending.insert(tab) {
            AgentCommandResult::Text(PendingWorkspacePicker::SELECTION_PENDING.into())
        } else {
            let selected = input
                .0
                .path
                .as_ref()
                .and_then(|path| Path::new(path).canonicalize().ok())
                .filter(|path| path.is_dir());
            match selected {
                Some(path) if picker.trusted(&path) => {
                    picker.spawn_accept(tab, agent, session, path, &mut commands);
                }
                path => {
                    picker.spawn_choose(tab, agent, session, path, &mut commands);
                }
            }
            AgentCommandResult::Text(PendingWorkspacePicker::SELECTION_REQUESTED.into())
        };
        commands
            .entity(operation)
            .insert(WorkspaceOutcome(result))
            .remove::<ChoiceInput>();
    }
}

fn prepare(
    requests: Query<(Entity, &AgentRequestGate, &PrepareInput), Without<CandidateIntent>>,
    actors: Actors,
    workspace: AgentWorkspaceState,
    mut commands: Commands,
) {
    for (operation, gate, input) in &requests {
        if !gate.active {
            continue;
        }
        let (agent, tab) = match actors.resolve(input.0.anchor) {
            Ok(target) => target,
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)))
                    .remove::<PrepareInput>();
                continue;
            }
        };
        let current = workspace.tabs.get(tab).ok().and_then(|tab| {
            WorkspaceCwd::from_tab(tab.startup_dir.as_deref())
                .ok()
                .flatten()
        });
        if let Some(current) = &current
            && CheckoutInfo::is_linked(current)
        {
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(AgentCommandResult::Text(
                    current.to_string_lossy().into_owned(),
                )))
                .remove::<PrepareInput>();
            continue;
        }
        let project = workspace
            .workspaces
            .get(tab)
            .ok()
            .and_then(|workspace| {
                WorkspaceCwd::from_tab(Some(&workspace.project_dir))
                    .ok()
                    .flatten()
            })
            .or_else(|| {
                workspace
                    .pending_projects
                    .get(tab)
                    .ok()
                    .map(|project| project.0.clone())
            })
            .or(current);
        let Some(project) = project else {
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(AgentCommandResult::Error(
                    "No Git project selected. Complete select_project and initialize Git first."
                        .into(),
                )))
                .remove::<PrepareInput>();
            continue;
        };
        if CheckoutInfo::try_from(project.as_path()).is_err() {
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(AgentCommandResult::Text(
                    project.to_string_lossy().into_owned(),
                )))
                .remove::<PrepareInput>();
            continue;
        }
        commands.entity(operation).insert(CandidateIntent {
            agent,
            tab,
            project,
        });
    }
}

fn prepare_candidate(
    requests: Query<(Entity, &PrepareInput, &CandidateIntent)>,
    workspace: AgentWorkspaceState,
    mut commands: Commands,
) {
    for (operation, input, candidate) in &requests {
        let agent = candidate.agent;
        let tab = candidate.tab;
        let project = candidate.project.clone();
        let candidate = if input.0.create {
            Ok(None)
        } else {
            match input.0.path.as_deref() {
                Some(path) => {
                    ExistingWorktreeCandidates::resolve(&project, Path::new(path)).map(Some)
                }
                None => ExistingWorktreeCandidates::for_project(&project)
                    .and_then(ExistingWorktreeCandidates::automatic),
            }
        };
        match candidate {
            Ok(Some(candidate)) => {
                commands.entity(operation).insert(PendingDirectory {
                    agent,
                    tab,
                    project,
                    directory: candidate.execution_dir,
                    previous_startup: workspace
                        .tabs
                        .get(tab)
                        .ok()
                        .and_then(|tab| tab.startup_dir.clone()),
                });
            }
            Ok(None) => {
                let name = input
                    .0
                    .task
                    .as_deref()
                    .filter(|task| !task.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| workspace.tabs.get(tab).ok().map(|tab| tab.name.clone()))
                    .unwrap_or_else(|| "task".into());
                let hint = WorktreeName::hint(&name, &project).0;
                commands.entity(operation).insert(CreateIntent {
                    tab,
                    agent,
                    project,
                    hint,
                });
            }
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)));
            }
        }
        commands
            .entity(operation)
            .remove::<(PrepareInput, CandidateIntent)>();
    }
}

fn create(
    requests: Query<(Entity, &AgentRequestGate, &CreateInput)>,
    actors: Actors,
    workspace: AgentWorkspaceState,
    active: FocusedSpace,
    hierarchy: vmux_contract::layout::space::SpaceHierarchy,
    settings: SpaceConfigRead,
    mut commands: Commands,
) {
    for (operation, gate, input) in &requests {
        if !gate.active {
            continue;
        }
        let (agent, tab) = match actors.resolve(input.0.anchor) {
            Ok(target) => target,
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)))
                    .remove::<CreateInput>();
                continue;
            }
        };
        let current = workspace.tabs.get(tab).ok().and_then(|tab| {
            WorkspaceCwd::from_tab(tab.startup_dir.as_deref())
                .ok()
                .flatten()
        });
        if workspace.worktrees.get(tab).is_ok()
            || current
                .as_ref()
                .is_some_and(|current| CheckoutInfo::is_linked(current))
        {
            let result = current
                .map(|path| AgentCommandResult::Text(path.to_string_lossy().into_owned()))
                .unwrap_or_else(|| {
                    AgentCommandResult::Error("tab worktree directory is missing".into())
                });
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(result))
                .remove::<CreateInput>();
            continue;
        }
        let space_id = hierarchy
            .id(tab)
            .or_else(|| active.id().map(str::to_string));
        let configured = space_id
            .as_deref()
            .and_then(|space| settings.startup_dir(space));
        let selected = workspace.workspaces.get(tab).ok().and_then(|workspace| {
            WorkspaceCwd::from_tab(Some(&workspace.project_dir))
                .ok()
                .flatten()
        });
        let Some(current) = current.or(configured).or_else(|| selected.clone()) else {
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(AgentCommandResult::Error(
                    "tab project directory is missing".into(),
                )))
                .remove::<CreateInput>();
            continue;
        };
        let project = selected.unwrap_or(current);
        let name = workspace
            .tabs
            .get(tab)
            .map(|tab| tab.name.clone())
            .unwrap_or_default();
        let hint = WorktreeName::hint(&name, &project).0;
        commands
            .entity(operation)
            .insert((
                PlainReply,
                CreateIntent {
                    tab,
                    agent,
                    project,
                    hint,
                },
            ))
            .remove::<CreateInput>();
    }
}

fn named(
    requests: Query<(Entity, &AgentRequestGate, &NamedInput)>,
    actors: Actors,
    workspace: AgentWorkspaceState,
    mut commands: Commands,
) {
    for (operation, gate, input) in &requests {
        if !gate.active {
            continue;
        }
        let (agent, tab) = match actors.resolve(input.0.anchor) {
            Ok(target) => target,
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)))
                    .remove::<NamedInput>();
                continue;
            }
        };
        let branch = input.0.branch.trim();
        if let Ok(worktree) = workspace.worktrees.get(tab) {
            let result = if worktree.branch != branch {
                AgentCommandResult::Error(format!(
                    "Tab already has a worktree on branch {}; requested {branch}",
                    worktree.branch
                ))
            } else {
                workspace
                    .tabs
                    .get(tab)
                    .ok()
                    .and_then(|tab| tab.startup_dir.clone())
                    .map(AgentCommandResult::Text)
                    .unwrap_or_else(|| {
                        AgentCommandResult::Error("tab worktree directory is missing".into())
                    })
            };
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(result))
                .remove::<NamedInput>();
            continue;
        }
        let project = input
            .0
            .project
            .as_deref()
            .and_then(|path| WorkspaceCwd::from_tab(Some(path)).ok().flatten())
            .or_else(|| {
                workspace
                    .pending_projects
                    .get(tab)
                    .ok()
                    .map(|project| project.0.clone())
            })
            .or_else(|| {
                workspace.workspaces.get(tab).ok().and_then(|workspace| {
                    WorkspaceCwd::from_tab(Some(&workspace.project_dir))
                        .ok()
                        .flatten()
                })
            })
            .or_else(|| {
                workspace.tabs.get(tab).ok().and_then(|tab| {
                    WorkspaceCwd::from_tab(tab.startup_dir.as_deref())
                        .ok()
                        .flatten()
                })
            });
        match project {
            Some(project) => {
                commands.entity(operation).insert(BranchIntent {
                    tab,
                    agent,
                    project,
                    branch: branch.into(),
                });
            }
            None => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(
                        "No project selected. Call select_project first.".into(),
                    )));
            }
        }
        commands.entity(operation).remove::<NamedInput>();
    }
}
