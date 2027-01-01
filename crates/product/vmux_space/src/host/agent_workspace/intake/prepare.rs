use std::path::Path;

use bevy_app::prelude::*;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_contract::agent::AgentRequestGate;
use vmux_contract::layout::tab::{Tab, TabWorkspace};
use vmux_git::worktree::{CheckoutInfo, LinkedCheckout, WorktreeName};

use super::super::super::cwd::WorkspaceCwd;
use super::super::super::workspace::{
    ExistingWorktreeCandidate, ExistingWorktreeCandidates, PendingProject,
};
use super::super::{
    CandidateIntent, CreateIntent, PendingDirectory, PrepareInput, WorkspaceOutcome,
};
use super::IntakePhase;

pub(super) struct PrepareIntakePlugin;

impl Plugin for PrepareIntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resolve, select_candidate)
                .chain()
                .in_set(IntakePhase::Prepare),
        );
    }
}

fn resolve(
    requests: Query<(Entity, &AgentRequestGate, &PrepareInput), Without<CandidateIntent>>,
    terms: Query<(Entity, &ProcessId, &ChildOf)>,
    ancestors: Query<(Option<&ChildOf>, Has<Tab>)>,
    tabs: Query<(&Tab, Option<&TabWorkspace>, Option<&PendingProject>)>,
    mut commands: Commands,
) {
    for (operation, gate, input) in &requests {
        if !gate.active {
            continue;
        }
        let mut resolved = Err("agent pane not found".to_string());
        for (agent, process, parent) in &terms {
            if *process != input.0.anchor {
                continue;
            }
            let mut current = parent.parent();
            resolved = loop {
                match ancestors.get(current) {
                    Ok((_, true)) => break Ok((agent, current)),
                    Ok((Some(parent), false)) => current = parent.parent(),
                    _ => break Err("no tab for agent".to_string()),
                }
            };
            break;
        }
        let (agent, tab) = match resolved {
            Ok(target) => target,
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)))
                    .remove::<PrepareInput>();
                continue;
            }
        };
        let tab_data = tabs.get(tab).ok();
        let current = tab_data.and_then(|(tab, _, _)| {
            WorkspaceCwd::try_from(tab.startup_dir.as_deref())
                .ok()
                .and_then(Option::<PathBuf>::from)
        });
        if let Some(current) = &current
            && LinkedCheckout::from(current.as_path()).0
        {
            commands
                .entity(operation)
                .insert(WorkspaceOutcome(AgentCommandResult::Text(
                    current.to_string_lossy().into_owned(),
                )))
                .remove::<PrepareInput>();
            continue;
        }
        let project = tab_data
            .and_then(|(_, workspace, _)| workspace)
            .and_then(|workspace| {
                WorkspaceCwd::try_from(Some(workspace.project_dir.as_str()))
                    .ok()
                    .and_then(Option::<PathBuf>::from)
            })
            .or_else(|| tab_data.and_then(|(_, _, pending)| pending.map(|p| p.0.clone())))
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

fn select_candidate(
    requests: Query<(Entity, &PrepareInput, &CandidateIntent)>,
    tabs: Query<&Tab>,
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
                    ExistingWorktreeCandidate::try_from((project.as_path(), Path::new(path)))
                        .map(Some)
                }
                None => ExistingWorktreeCandidates::try_from(project.as_path())
                    .and_then(Option::<ExistingWorktreeCandidate>::try_from),
            }
        };
        match candidate {
            Ok(Some(candidate)) => {
                commands.entity(operation).insert(PendingDirectory {
                    agent,
                    tab,
                    project,
                    directory: candidate.execution_dir,
                    previous_startup: tabs.get(tab).ok().and_then(|tab| tab.startup_dir.clone()),
                });
            }
            Ok(None) => {
                let name = input
                    .0
                    .task
                    .as_deref()
                    .filter(|task| !task.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| tabs.get(tab).ok().map(|tab| tab.name.clone()))
                    .unwrap_or_else(|| "task".into());
                let hint = WorktreeName::from((name.as_str(), project.as_path())).0;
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
