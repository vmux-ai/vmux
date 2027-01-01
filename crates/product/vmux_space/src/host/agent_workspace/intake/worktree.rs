use std::collections::BTreeMap;

use bevy_app::prelude::*;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_contract::agent::AgentRequestGate;
use vmux_contract::layout::space::{FocusedSpace, SpaceHierarchy};
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_git::worktree::{LinkedCheckout, WorktreeName};
use vmux_manifest::settings::SettingsDocument;

use super::super::super::cwd::WorkspaceCwd;
use super::super::super::workspace::PendingProject;
use super::super::{
    BranchIntent, CreateInput, CreateIntent, NamedInput, PlainReply, WorkspaceOutcome,
};
use super::IntakePhase;
use crate::settings::{SpaceConfig, StartupDir};

pub(super) struct WorktreeIntakePlugin;

impl Plugin for WorktreeIntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (create, named).chain().in_set(IntakePhase::Worktree),
        );
    }
}

fn create(
    requests: Query<(Entity, &AgentRequestGate, &CreateInput)>,
    terms: Query<(Entity, &ProcessId, &ChildOf)>,
    nodes: Query<(
        Option<&ChildOf>,
        Option<&Tab>,
        Has<TabWorktree>,
        Option<&TabWorkspace>,
    )>,
    active: FocusedSpace,
    hierarchy: SpaceHierarchy,
    config: Query<&SpaceConfig>,
    settings_document: Query<&SettingsDocument>,
    mut commands: Commands,
) {
    let empty = BTreeMap::new();
    let spaces = config.iter().next().map_or(&empty, |c| &c.spaces);
    let global = settings_document
        .iter()
        .next()
        .and_then(|doc| doc.values.get("terminal"))
        .and_then(|terminal| terminal.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    for (operation, gate, input) in &requests {
        if !gate.active {
            continue;
        }
        let mut resolved = Err("agent pane not found".to_string());
        if let Some((agent, _, parent)) = terms.iter().find(|(_, p, _)| **p == input.0.anchor) {
            let mut current = parent.parent();
            resolved = loop {
                match nodes.get(current) {
                    Ok((_, Some(_), _, _)) => break Ok((agent, current)),
                    Ok((Some(parent), None, _, _)) => current = parent.parent(),
                    _ => break Err("no tab for agent".to_string()),
                }
            };
        }
        let (agent, tab) = match resolved {
            Ok(target) => target,
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)))
                    .remove::<CreateInput>();
                continue;
            }
        };
        let node = nodes.get(tab).ok();
        let tab_ref = node.and_then(|(_, tab, _, _)| tab);
        let current = tab_ref.and_then(|t| {
            WorkspaceCwd::try_from(t.startup_dir.as_deref())
                .ok()
                .and_then(Option::<PathBuf>::from)
        });
        if node.is_some_and(|(_, _, has_wt, _)| has_wt)
            || current
                .as_ref()
                .is_some_and(|c| LinkedCheckout::from(c.as_path()).0)
        {
            let result = current.map_or_else(
                || AgentCommandResult::Error("tab worktree directory is missing".into()),
                |path| AgentCommandResult::Text(path.to_string_lossy().into_owned()),
            );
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
            .and_then(|space| StartupDir::try_from((spaces, global, space, None)).ok())
            .map(|dir| dir.path);
        let selected = node.and_then(|(_, _, _, ws)| ws).and_then(|ws| {
            WorkspaceCwd::try_from(Some(ws.project_dir.as_str()))
                .ok()
                .and_then(Option::<PathBuf>::from)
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
        let name = tab_ref.map(|t| t.name.as_str()).unwrap_or_default();
        let hint = WorktreeName::from((name, project.as_path())).0;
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
    terms: Query<(Entity, &ProcessId, &ChildOf)>,
    ancestors: Query<(Option<&ChildOf>, Has<Tab>)>,
    tabs: Query<(
        &Tab,
        Option<&TabWorktree>,
        Option<&TabWorkspace>,
        Option<&PendingProject>,
    )>,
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
                    .remove::<NamedInput>();
                continue;
            }
        };
        let branch = input.0.branch.trim();
        let tab_data = tabs.get(tab).ok();
        if let Some(worktree) = tab_data.and_then(|(_, wt, _, _)| wt) {
            let result = if worktree.branch != branch {
                AgentCommandResult::Error(format!(
                    "Tab already has a worktree on branch {}; requested {branch}",
                    worktree.branch
                ))
            } else {
                tab_data
                    .and_then(|(tab, _, _, _)| tab.startup_dir.clone())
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
            .and_then(|path| {
                WorkspaceCwd::try_from(Some(path))
                    .ok()
                    .and_then(Option::<PathBuf>::from)
            })
            .or_else(|| tab_data.and_then(|(_, _, _, pending)| pending.map(|p| p.0.clone())))
            .or_else(|| {
                tab_data
                    .and_then(|(_, _, workspace, _)| workspace)
                    .and_then(|workspace| {
                        WorkspaceCwd::try_from(Some(workspace.project_dir.as_str()))
                            .ok()
                            .and_then(Option::<PathBuf>::from)
                    })
            })
            .or_else(|| {
                tab_data.and_then(|(tab, _, _, _)| {
                    WorkspaceCwd::try_from(tab.startup_dir.as_deref())
                        .ok()
                        .and_then(Option::<PathBuf>::from)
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
