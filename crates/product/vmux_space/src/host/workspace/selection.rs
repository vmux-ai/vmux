use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::protocol::ClientMessage;
use vmux_contract::agent::AgentContinuationRequest;
use vmux_contract::layout::tab::{
    Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable,
};
use vmux_contract::session::event::ChatChoiceSelected;
use vmux_contract::session::surface::{ChatSynced, PendingAgentChoice, SessionView};
use vmux_contract::session::{Session, SessionId};
use vmux_ecs::{Cwd, DomainSet, EntityTarget, OperationState, PipelinePlugin};
use vmux_git::worktree::{
    CheckoutInfo, GeneratedTabName, InitCheckout, LinkedCheckout, TabWorktreeReady,
};
use vmux_manifest::command::ResolvedLocale;
use vmux_transport::{ServiceMessageSet, ServiceRequest};
use vmux_ui::i18n::LocalizedText;
use vmux_window::dialog::{FolderPickOutcome, NativeDialogPlugin, NativeDialogSet};

use super::super::agent_workspace::AgentWorkspaceRequestSet;
use super::{PendingProject, RepositoryNeedsWorktree};

pub(super) struct WorkspaceSelectionPlugin;

impl Plugin for WorkspaceSelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, NativeDialogPlugin))
            .add_observer(initialize_git_agent_choice)
            .add_systems(
                Update,
                (apply_picker, ApplyDeferred, finish_picker)
                    .chain()
                    .after(NativeDialogSet::Collect)
                    .after(AgentWorkspaceRequestSet)
                    .in_set(DomainSet::Command)
                    .after(ServiceMessageSet),
            );
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub(super) struct InitializeGitAgentChoice {
    pub(crate) tab_entity: Entity,
    pub(crate) workspace: PathBuf,
}

impl InitializeGitAgentChoice {
    pub(super) const QUESTION_ID: &'static str = "space-initialize-git-question";
    pub(super) const OPTION_IDS: [&'static str; 2] = ["space-initialize-git", "space-not-now"];
}

#[derive(Component)]
pub(crate) struct PendingWorkspacePicker {
    pub(in crate::host) tab_entity: Entity,
    pub(in crate::host) agent_entity: Entity,
    pub(in crate::host) session_entity: Entity,
}

impl PendingWorkspacePicker {
    pub(crate) const SELECTION_REQUESTED: &'static str = "Project selection requested. Stop this turn and wait. vmux will resume this same conversation after the user chooses or cancels.";

    pub(crate) const SELECTION_PENDING: &'static str = "Project selection is already pending. Stop this turn and wait. vmux will resume this same conversation after the user chooses or cancels.";
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct SelectedWorkspace {
    tab_entity: Entity,
    agent_entity: Entity,
    session_entity: Entity,
    execution_dir: PathBuf,
    is_git: bool,
}

#[derive(Clone, Copy)]
pub(super) struct SelectionContinuation<'a>(
    pub(super) Option<&'a Path>,
    pub(super) bool,
    pub(super) &'a str,
);

impl From<SelectionContinuation<'_>> for String {
    fn from(SelectionContinuation(path, is_git, message): SelectionContinuation<'_>) -> Self {
        match (path, is_git) {
            (Some(path), true) => format!(
                "VMUX PROJECT SELECTION COMPLETED: Git project {} is ready for reading and inspection. Continue the original user request in this same conversation. Immediately before the first edit, write, test, build, or other mutation, call create_worktree; if it reports multiple candidates, ask the user whether to create or choose an existing worktree.",
                path.display()
            ),
            (Some(path), false) => format!(
                "VMUX PROJECT SELECTION COMPLETED: Project {} is ready without Git. Continue the original user request in this same conversation. Do not call create_worktree unless Git is initialized later.",
                path.display()
            ),
            (None, _) => format!(
                "VMUX PROJECT SELECTION DID NOT COMPLETE: {message}. Do not retry automatically. Wait for the user to request project selection again."
            ),
        }
    }
}

fn initialize_git_agent_choice(
    trigger: On<vmux_ecs::UiEvent<ChatChoiceSelected>>,
    choices: Query<(&PendingAgentChoice, &InitializeGitAgentChoice)>,
    mut continuations: MessageWriter<AgentContinuationRequest>,
    tabs: Query<(), With<Tab>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok((choice, initialize)) = choices.get(event.page) else {
        return;
    };
    if choice.options.get(event.payload.index as usize).is_none() {
        return;
    }
    let continuation = if !tabs.contains(initialize.tab_entity) {
        String::from(SelectionContinuation(
            None,
            false,
            "The project tab no longer exists",
        ))
    } else if event.payload.index == 0 {
        match CheckoutInfo::try_from(InitCheckout(&initialize.workspace)) {
            Ok(checkout) => format!(
                "VMUX NEW PROJECT READY: Git project {} is the dedicated project root. Continue the original user request immediately in this directory. Do not call create_worktree for this project.",
                checkout.root.display()
            ),
            Err(error) => format!(
                "VMUX GIT INITIALIZATION FAILED: {}. Project {} remains selected and usable without Git. Continue the original user request in this same conversation. Do not call create_worktree.",
                error.0,
                initialize.workspace.display()
            ),
        }
    } else {
        String::from(SelectionContinuation(
            Some(initialize.workspace.as_path()),
            false,
            "",
        ))
    };
    continuations.write(AgentContinuationRequest {
        session: choice.session_entity,
        context: continuation,
    });
    commands
        .entity(event.page)
        .remove::<(PendingAgentChoice, InitializeGitAgentChoice)>()
        .remove::<ChatSynced>();
}

fn apply_picker(
    pickers: Query<(
        Entity,
        &PendingWorkspacePicker,
        Option<&FolderPickOutcome>,
        &OperationState,
    )>,
    mut tabs: Query<&mut Tab>,
    mut sessions: Query<(&SessionId, &mut Cwd), With<Session>>,
    ancestors: Query<(Option<&ChildOf>, Option<&EntityTarget<Session>>)>,
    mut continuations: MessageWriter<AgentContinuationRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for (picker_entity, picker, result, state) in &pickers {
        let selected = match result {
            Some(result) => result.0.clone(),
            None if !matches!(state, OperationState::Pending | OperationState::Running) => None,
            None => continue,
        };
        let validated = selected
            .ok_or_else(|| "The user cancelled project selection".to_string())
            .and_then(|p| {
                p.canonicalize()
                    .map_err(|e| format!("The selected project directory is invalid: {e}"))
            })
            .and_then(|p| {
                p.is_dir()
                    .then_some(p)
                    .ok_or_else(|| "The selected project is not a directory".to_string())
            })
            .and_then(|p| {
                let is_git = p.join(".git").exists();
                let needs_wt = if is_git {
                    CheckoutInfo::try_from(p.as_path()).map_err(|e| {
                        format!(
                            "The selected project could not be prepared: selected project has invalid Git metadata: {}",
                            e.0
                        )
                    })?;
                    !LinkedCheckout::from(p.as_path()).0
                } else {
                    false
                };
                let tab = tabs
                    .get_mut(picker.tab_entity)
                    .map_err(|_| "The project tab no longer exists".to_string())?;
                Ok((p, is_git, needs_wt, tab))
            });
        let (selected, is_git, needs_worktree, mut tab) = match validated {
            Ok(ok) => ok,
            Err(message) => {
                continuations.write(AgentContinuationRequest {
                    session: picker.session_entity,
                    context: String::from(SelectionContinuation(None, false, &message)),
                });
                commands.entity(picker_entity).despawn();
                continue;
            }
        };
        let selected_str = selected.to_string_lossy().into_owned();
        tab.startup_dir = Some(selected_str.clone());
        if GeneratedTabName::from(tab.name.as_str()).0
            && let Some(name) = selected.file_name().and_then(|n| n.to_str())
            && !name.is_empty()
        {
            tab.name = name.to_string();
        }
        let mut tab_cmd = commands.entity(picker.tab_entity);
        tab_cmd
            .insert((
                TabWorkspace {
                    project_dir: selected_str.clone(),
                },
                TabDirDecided,
            ))
            .remove::<(
                PendingProject,
                RepositoryNeedsWorktree,
                TabWorktree,
                TabWorktreeReady,
                TabWorktreeUnavailable,
            )>();
        if needs_worktree {
            tab_cmd.insert(RepositoryNeedsWorktree);
        }
        let mut current = picker.agent_entity;
        while let Ok((parent, target)) = ancestors.get(current) {
            if let Some(target) = target {
                if let Ok((sid, mut cwd)) = sessions.get_mut(Entity::from(*target)) {
                    cwd.0 = selected.clone();
                    service_requests.write(ServiceRequest(ClientMessage::RebindAcpWorkspace {
                        sid: sid.0.clone(),
                        cwd: selected_str,
                    }));
                }
                break;
            }
            let Some(parent) = parent else { break };
            current = parent.parent();
        }
        commands
            .entity(picker_entity)
            .remove::<PendingWorkspacePicker>()
            .insert(SelectedWorkspace {
                tab_entity: picker.tab_entity,
                agent_entity: picker.agent_entity,
                session_entity: picker.session_entity,
                execution_dir: selected,
                is_git,
            });
    }
}

fn finish_picker(
    selected: Populated<(Entity, &SelectedWorkspace)>,
    chat_views: Query<(), With<SessionView>>,
    locales: Query<&ResolvedLocale>,
    mut continuations: MessageWriter<AgentContinuationRequest>,
    mut commands: Commands,
) {
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_default();
    for (entity, workspace) in &selected {
        if workspace.is_git {
            continuations.write(AgentContinuationRequest {
                session: workspace.session_entity,
                context: String::from(SelectionContinuation(
                    Some(workspace.execution_dir.as_path()),
                    true,
                    "",
                )),
            });
        } else if chat_views.contains(workspace.agent_entity) {
            commands
                .entity(workspace.agent_entity)
                .insert((
                    PendingAgentChoice {
                        session_entity: workspace.session_entity,
                        question: String::from(LocalizedText(
                            &locale,
                            InitializeGitAgentChoice::QUESTION_ID,
                        )),
                        options: InitializeGitAgentChoice::OPTION_IDS
                            .into_iter()
                            .map(|id| String::from(LocalizedText(&locale, id)))
                            .collect(),
                    },
                    InitializeGitAgentChoice {
                        tab_entity: workspace.tab_entity,
                        workspace: workspace.execution_dir.clone(),
                    },
                ))
                .remove::<ChatSynced>();
        } else {
            continuations.write(AgentContinuationRequest {
                session: workspace.session_entity,
                context: format!(
                    "VMUX PROJECT SELECTION COMPLETED: Project {} is ready without Git. Ask the user: \"Initialize Git repository?\" If yes, initialize Git in this exact project and continue directly in the project root without calling create_worktree. If no, continue the original request without a worktree.",
                    workspace.execution_dir.display()
                ),
            });
        }
        commands.entity(entity).despawn();
    }
}
