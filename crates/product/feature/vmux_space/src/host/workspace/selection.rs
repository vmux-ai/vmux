use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::agent::{AgentContinuationRequest, AgentSessionRoot};
use vmux_contract::layout::tab::Tab;
use vmux_contract::session::event::ChatChoiceSelected;
use vmux_contract::session::surface::{ChatSynced, PendingAgentChoice, SessionView};
use vmux_ecs::{
    DomainSet, JobWake, OperationBundle, OperationState, OperationTarget, PipelinePlugin,
};
use vmux_feature::command::ResolvedLocale;
use vmux_git::worktree::CheckoutInfo;
use vmux_profile::{ProjectsRootFilter, ProjectsRootQuery};
use vmux_transport::{ServiceMessageSet, ServiceRequest};
use vmux_ui::i18n::Locale;
use vmux_window::dialog::{FolderPickOutcome, FolderPickSpec, NativeDialogPlugin, NativeDialogSet};

use super::super::agent_workspace::AgentWorkspaceRequestSet;
use super::AgentWorkspaceState;

pub(super) struct WorkspaceSelectionPlugin;

impl Plugin for WorkspaceSelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, NativeDialogPlugin))
            .add_observer(initialize_git_agent_choice)
            .add_systems(
                Update,
                drain_picker_tasks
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
    tab_entity: Entity,
    agent_entity: Entity,
    session_entity: Entity,
}

impl PendingWorkspacePicker {
    pub(crate) const SELECTION_REQUESTED: &'static str = "Project selection requested. Stop this turn and wait. vmux will resume this same conversation after the user chooses or cancels.";

    pub(crate) const SELECTION_PENDING: &'static str = "Project selection is already pending. Stop this turn and wait. vmux will resume this same conversation after the user chooses or cancels.";
}

pub(super) struct SelectionContinuation<'a>(pub(super) &'a Path);

impl SelectionContinuation<'_> {
    pub(super) fn git_ready(&self) -> String {
        format!(
            "VMUX PROJECT SELECTION COMPLETED: Git project {} is ready for reading and inspection. Continue the original user request in this same conversation. Immediately before the first edit, write, test, build, or other mutation, call create_worktree; if it reports multiple candidates, ask the user whether to create or choose an existing worktree.",
            self.0.display()
        )
    }

    fn new_git_ready(&self) -> String {
        format!(
            "VMUX NEW PROJECT READY: Git project {} is the dedicated project root. Continue the original user request immediately in this directory. Do not call create_worktree for this project.",
            self.0.display()
        )
    }

    pub(super) fn plain_ready(&self) -> String {
        format!(
            "VMUX PROJECT SELECTION COMPLETED: Project {} is ready without Git. Continue the original user request in this same conversation. Do not call create_worktree unless Git is initialized later.",
            self.0.display()
        )
    }

    fn git_initialization_failed(&self, error: &str) -> String {
        format!(
            "VMUX GIT INITIALIZATION FAILED: {error}. Project {} remains selected and usable without Git. Continue the original user request in this same conversation. Do not call create_worktree.",
            self.0.display()
        )
    }

    pub(super) fn failed(message: &str) -> String {
        format!(
            "VMUX PROJECT SELECTION DID NOT COMPLETE: {message}. Do not retry automatically. Wait for the user to request project selection again."
        )
    }
}

#[derive(SystemParam)]
pub(in crate::host) struct AgentWorkspacePicker<'w, 's> {
    pickers: Query<'w, 's, &'static PendingWorkspacePicker>,
    choices: Query<'w, 's, &'static PendingAgentChoice>,
    session_roots: Query<'w, 's, (), With<AgentSessionRoot>>,
    projects: Query<'w, 's, ProjectsRootQuery, ProjectsRootFilter>,
    wake: Option<Res<'w, JobWake>>,
}

impl AgentWorkspacePicker<'_, '_> {
    pub(in crate::host) fn pending_tabs(&self) -> HashSet<Entity> {
        self.pickers
            .iter()
            .map(|picker| picker.tab_entity)
            .collect()
    }

    pub(in crate::host) fn choice_pending(&self, agent: Entity) -> bool {
        self.choices.contains(agent)
    }

    pub(in crate::host) fn session(
        &self,
        entity: Entity,
        child_of: &Query<&ChildOf>,
    ) -> Option<Entity> {
        let mut current = entity;
        loop {
            if self.session_roots.contains(current) {
                return Some(current);
            }
            current = child_of.get(current).ok()?.parent();
        }
    }

    pub(in crate::host) fn spawn_choose(
        &self,
        tab: Entity,
        agent: Entity,
        session: Entity,
        requested: Option<PathBuf>,
        commands: &mut Commands,
    ) {
        let initial_dir = requested
            .filter(|path| path.is_dir())
            .or_else(|| {
                self.projects
                    .single()
                    .map_err(vmux_profile::ProjectsRootError::from)
                    .and_then(|item| item.path())
                    .ok()
                    .map(Path::to_path_buf)
                    .filter(|path| path.is_dir())
            })
            .or_else(|| std::env::current_dir().ok().filter(|path| path.is_dir()))
            .or_else(|| {
                vmux_path::UserHome::current()
                    .map(PathBuf::from)
                    .filter(|path| path.is_dir())
            })
            .unwrap_or_else(|| PathBuf::from("/"));
        commands.spawn((
            OperationBundle::named("space.workspace_picker"),
            OperationTarget::new(tab),
            PendingWorkspacePicker {
                tab_entity: tab,
                agent_entity: agent,
                session_entity: session,
            },
            FolderPickSpec::default()
                .titled("Choose existing project")
                .in_directory(initial_dir),
        ));
    }

    pub(in crate::host) fn spawn_accept(
        &self,
        tab: Entity,
        agent: Entity,
        session: Entity,
        path: PathBuf,
        commands: &mut Commands,
    ) {
        commands.spawn((
            OperationBundle::named("space.workspace_accept").running(),
            OperationTarget::new(tab),
            PendingWorkspacePicker {
                tab_entity: tab,
                agent_entity: agent,
                session_entity: session,
            },
            FolderPickOutcome(Some(path)),
        ));
        if let Some(wake) = self.wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }

    pub(in crate::host) fn trusted(&self, path: &Path) -> bool {
        self.projects.single().is_ok_and(|item| item.contains(path))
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
        SelectionContinuation::failed("The project tab no longer exists")
    } else if event.payload.index == 0 {
        match CheckoutInfo::initialize(&initialize.workspace) {
            Ok(checkout) => SelectionContinuation(&checkout.root).new_git_ready(),
            Err(error) => {
                SelectionContinuation(&initialize.workspace).git_initialization_failed(&error.0)
            }
        }
    } else {
        SelectionContinuation(&initialize.workspace).plain_ready()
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

fn drain_picker_tasks(
    pickers: Query<(
        Entity,
        &PendingWorkspacePicker,
        Option<&FolderPickOutcome>,
        &OperationState,
    )>,
    chat_views: Query<(), With<SessionView>>,
    mut workspace: AgentWorkspaceState,
    mut commands: Commands,
    mut continuations: MessageWriter<AgentContinuationRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
    locales: Query<&ResolvedLocale>,
) {
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    for (picker_entity, picker, result, state) in &pickers {
        let selected = match result {
            Some(result) => result.0.clone(),
            None if !matches!(state, OperationState::Pending | OperationState::Running) => None,
            None => continue,
        };
        let continuation = match selected {
            None => Some(SelectionContinuation::failed(
                "The user cancelled project selection",
            )),
            Some(selected) => match selected.canonicalize() {
                Ok(selected) if selected.is_dir() => {
                    if workspace.tabs.get(picker.tab_entity).is_err() {
                        Some(SelectionContinuation::failed(
                            "The project tab no longer exists",
                        ))
                    } else {
                        match workspace.activate_selected(
                            picker.tab_entity,
                            picker.agent_entity,
                            &selected,
                            &mut commands,
                        ) {
                            Ok((execution_dir, rebind, is_git)) => {
                                if let Some(message) = rebind {
                                    service_requests.write(ServiceRequest(message));
                                }
                                if is_git {
                                    Some(SelectionContinuation(&execution_dir).git_ready())
                                } else if chat_views.contains(picker.agent_entity) {
                                    commands
                                        .entity(picker.agent_entity)
                                        .insert((
                                            PendingAgentChoice {
                                                session_entity: picker.session_entity,
                                                question: locale.translate(
                                                    InitializeGitAgentChoice::QUESTION_ID,
                                                ),
                                                options: InitializeGitAgentChoice::OPTION_IDS
                                                    .into_iter()
                                                    .map(|id| locale.translate(id))
                                                    .collect(),
                                            },
                                            InitializeGitAgentChoice {
                                                tab_entity: picker.tab_entity,
                                                workspace: execution_dir,
                                            },
                                        ))
                                        .remove::<ChatSynced>();
                                    None
                                } else {
                                    Some(format!(
                                        "VMUX PROJECT SELECTION COMPLETED: Project {} is ready without Git. Ask the user: \"Initialize Git repository?\" If yes, initialize Git in this exact project and continue directly in the project root without calling create_worktree. If no, continue the original request without a worktree.",
                                        execution_dir.display()
                                    ))
                                }
                            }
                            Err(error) => Some(SelectionContinuation::failed(&format!(
                                "The selected project could not be prepared: {error}"
                            ))),
                        }
                    }
                }
                Ok(_) => Some(SelectionContinuation::failed(
                    "The selected project is not a directory",
                )),
                Err(error) => Some(SelectionContinuation::failed(&format!(
                    "The selected project directory is invalid: {error}"
                ))),
            },
        };
        if let Some(continuation) = continuation {
            continuations.write(AgentContinuationRequest {
                session: picker.session_entity,
                context: continuation,
            });
        }
        commands.entity(picker_entity).despawn();
    }
}
