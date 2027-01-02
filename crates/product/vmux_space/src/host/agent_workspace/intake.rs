use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_contract::agent::{AgentRequestGate, AgentSessionRoot};
use vmux_contract::layout::tab::Tab;
use vmux_contract::session::surface::{PendingAgentChoice, USER_CHOICE_REQUESTED};
use vmux_ecs::{JobWake, OperationBundle, OperationTarget};
use vmux_path::UserHome;
use vmux_profile::{ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};
use vmux_window::dialog::{FolderPickOutcome, FolderPickSpec};

use super::super::workspace::PendingWorkspacePicker;
use super::{ChoiceInput, IntakeSet, WorkspaceOutcome};
use prepare::PrepareIntakePlugin;
use worktree::WorktreeIntakePlugin;

mod prepare;
mod worktree;

pub(super) struct WorkspaceIntakePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IntakePhase {
    Choose,
    Prepare,
    Worktree,
}

impl Plugin for WorkspaceIntakePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                IntakePhase::Choose,
                IntakePhase::Prepare,
                IntakePhase::Worktree,
            )
                .chain()
                .in_set(IntakeSet),
        )
        .add_plugins((PrepareIntakePlugin, WorktreeIntakePlugin))
        .add_systems(
            Update,
            (resolve_choice, ApplyDeferred, open_choice)
                .chain()
                .in_set(IntakePhase::Choose),
        );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ResolvedChoice {
    agent: Entity,
    tab: Entity,
    session: Entity,
    path: Option<String>,
}

fn resolve_choice(
    requests: Query<(Entity, &AgentRequestGate, &ChoiceInput)>,
    terms: Query<(Entity, &ProcessId, &ChildOf)>,
    ancestors: Query<(Option<&ChildOf>, Has<Tab>, Has<AgentSessionRoot>)>,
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
                    Ok((_, true, _)) => break Ok((agent, current)),
                    Ok((Some(parent), false, _)) => current = parent.parent(),
                    _ => break Err("no tab for agent".to_string()),
                }
            };
            break;
        }
        let target = resolved.and_then(|(agent, tab)| {
            let mut current = agent;
            let session = loop {
                match ancestors.get(current) {
                    Ok((_, _, true)) => break Some(current),
                    Ok((Some(parent), _, false)) => current = parent.parent(),
                    _ => break None,
                }
            };
            session
                .map(|session| (agent, tab, session))
                .ok_or_else(|| "agent session not found".to_string())
        });
        match target {
            Ok((agent, tab, session)) => {
                commands
                    .entity(operation)
                    .insert(ResolvedChoice {
                        agent,
                        tab,
                        session,
                        path: input.0.path.clone(),
                    })
                    .remove::<ChoiceInput>();
            }
            Err(error) => {
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(error)))
                    .remove::<ChoiceInput>();
            }
        }
    }
}

fn open_choice(
    requests: Populated<(Entity, &ResolvedChoice)>,
    pickers: Query<&PendingWorkspacePicker>,
    choices: Query<(), With<PendingAgentChoice>>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut pending: HashSet<Entity> = pickers.iter().map(|picker| picker.tab_entity).collect();
    for (operation, choice) in &requests {
        let result = if choices.contains(choice.agent) {
            AgentCommandResult::Text(USER_CHOICE_REQUESTED.into())
        } else if !pending.insert(choice.tab) {
            AgentCommandResult::Text(PendingWorkspacePicker::SELECTION_PENDING.into())
        } else {
            let selected = choice
                .path
                .as_ref()
                .and_then(|path| Path::new(path).canonicalize().ok())
                .filter(|path| path.is_dir());
            let trusted = selected.as_ref().is_some_and(|path| {
                projects.single().is_ok_and(|item| {
                    <&Path>::try_from(item).is_ok_and(|root| path.starts_with(root))
                })
            });
            let picker = PendingWorkspacePicker {
                tab_entity: choice.tab,
                agent_entity: choice.agent,
                session_entity: choice.session,
            };
            match selected {
                Some(path) if trusted => {
                    commands.spawn((
                        OperationBundle::named("space.workspace_accept").running(),
                        OperationTarget::new(choice.tab),
                        picker,
                        FolderPickOutcome(Some(path)),
                    ));
                    if let Some(wake) = wake.as_deref() {
                        wake.0.wake_by_ref();
                    }
                }
                path => {
                    let initial_dir = path
                        .filter(|path| path.is_dir())
                        .or_else(|| {
                            projects
                                .single()
                                .map_err(ProjectsRootError::from)
                                .and_then(<&Path>::try_from)
                                .ok()
                                .map(Path::to_path_buf)
                                .filter(|path| path.is_dir())
                        })
                        .or_else(|| env::current_dir().ok().filter(|path| path.is_dir()))
                        .or_else(|| {
                            UserHome::try_from(())
                                .ok()
                                .map(PathBuf::from)
                                .filter(|p| p.is_dir())
                        })
                        .unwrap_or_else(|| PathBuf::from("/"));
                    commands.spawn((
                        OperationBundle::named("space.workspace_picker"),
                        OperationTarget::new(choice.tab),
                        picker,
                        FolderPickSpec {
                            title: Some("Choose existing project".into()),
                            directory: Some(initial_dir),
                        },
                    ));
                }
            }
            AgentCommandResult::Text(PendingWorkspacePicker::SELECTION_REQUESTED.into())
        };
        commands
            .entity(operation)
            .insert(WorkspaceOutcome(result))
            .remove::<ResolvedChoice>();
    }
}
