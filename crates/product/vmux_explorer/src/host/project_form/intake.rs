use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationTarget, UiEvent};
use vmux_project::ProjectRoute;
use vmux_project::contract::{ProjectFolderPickRequest, ProjectFormUiState, ProjectSaveRequest};
use vmux_window::dialog::FolderPickSpec;

use super::{FinishFormFeedback, FolderTask, ProjectFormSession, SaveDraft, SelectedFolder};

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(pick).add_observer(save);
    }
}

fn pick(
    trigger: On<UiEvent<ProjectFolderPickRequest>>,
    pages: Query<&vmux_ecs::PageMetadata>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages
        .get(event.page)
        .is_ok_and(|page| <&str>::try_from(ProjectRoute(&page.url)).is_ok())
    {
        return;
    }
    let published = match sessions.get_mut(event.page) {
        Ok(mut session) => {
            if session.state.request_id == event.payload.request_id && session.state.pending {
                return;
            }
            if session.state.request_id != event.payload.request_id {
                session.state.folder = None;
            }
            session.state.request_id = event.payload.request_id.clone();
            session.state.pending = true;
            session.state.error = None;
            session.state.saved = None;
            session.state.clone()
        }
        Err(_) => {
            let state = ProjectFormUiState {
                request_id: event.payload.request_id.clone(),
                pending: true,
                ..Default::default()
            };
            commands.entity(event.page).insert(ProjectFormSession {
                url: String::new(),
                state: state.clone(),
            });
            state
        }
    };
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectFormUiState>::from_event(
        event.page, &published,
    ));
    let request = FolderPickSpec {
        title: Some(vmux_i18n::translate("project-import")),
        directory: (!event.payload.directory.is_empty())
            .then(|| PathBuf::from(event.payload.directory.clone())),
    };
    commands.spawn((
        OperationBundle::named("explorer.project_folder_picker"),
        OperationTarget::new(event.page),
        FolderTask {
            webview: event.page,
            request_id: event.payload.request_id.clone(),
        },
        request,
    ));
}

fn save(
    trigger: On<UiEvent<ProjectSaveRequest>>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    pages: Query<&vmux_ecs::PageMetadata>,
    selected: Query<&SelectedFolder>,
    mut sessions: Query<&mut ProjectFormSession>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages
        .get(event.page)
        .is_ok_and(|page| <&str>::try_from(ProjectRoute(&page.url)).is_ok())
    {
        return;
    }
    let published = match sessions.get_mut(event.page) {
        Ok(mut session) => {
            if session.state.request_id == event.payload.request_id && session.state.pending {
                return;
            }
            if session.state.request_id != event.payload.request_id {
                session.state.folder = None;
            }
            session.state.request_id = event.payload.request_id.clone();
            session.state.pending = true;
            session.state.error = None;
            session.state.saved = None;
            session.state.clone()
        }
        Err(_) => {
            let state = ProjectFormUiState {
                request_id: event.payload.request_id.clone(),
                pending: true,
                ..Default::default()
            };
            commands.entity(event.page).insert(ProjectFormSession {
                url: String::new(),
                state: state.clone(),
            });
            state
        }
    };
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectFormUiState>::from_event(
        event.page, &published,
    ));
    let root = match projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    {
        Ok(root) => root.to_path_buf(),
        Err(error) => {
            commands.queue(FinishFormFeedback {
                webview: event.page,
                request_id: event.payload.request_id.clone(),
                result: Err(error.to_string()),
                saved: None,
            });
            return;
        }
    };
    let chosen = selected
        .get(event.page)
        .ok()
        .filter(|selected| selected.request_id == event.payload.request_id)
        .map(|selected| selected.directory.clone());
    commands
        .spawn(OperationBundle::named("project.save"))
        .insert((
            OperationTarget::new(event.page),
            SaveDraft {
                root,
                webview: event.page,
                request: event.payload.clone(),
                selected: chosen,
            },
        ));
}
