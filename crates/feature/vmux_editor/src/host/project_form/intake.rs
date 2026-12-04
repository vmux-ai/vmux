use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::{OperationBundle, OperationTarget};
use vmux_window::dialog::FolderPickRequest;

use super::{Feedback, FolderTask, SaveDraft, SelectedFolder};
use crate::project::{ProjectFolderPickRequest, ProjectRoute, ProjectSaveRequest};

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(pick).add_observer(save);
    }
}

fn pick(
    trigger: On<UiInput<ProjectFolderPickRequest>>,
    pages: Query<&vmux_ecs::PageMetadata>,
    mut feedback: Feedback,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages
        .get(event.webview)
        .is_ok_and(|page| ProjectRoute::is_page(&page.url))
        || !feedback.start(event.webview, &event.payload.request_id)
    {
        return;
    }
    let mut request =
        FolderPickRequest::default().titled(vmux_ui::i18n::translate("project-import"));
    if !event.payload.directory.is_empty() {
        request = request.in_directory(event.payload.directory.clone());
    }
    commands.spawn((
        OperationBundle::named("editor.project_folder_picker"),
        OperationTarget::new(event.webview),
        FolderTask {
            webview: event.webview,
            request_id: event.payload.request_id.clone(),
        },
        request,
    ));
}

#[derive(SystemParam)]
struct SourceSelection<'w, 's> {
    pages: Query<'w, 's, &'static vmux_ecs::PageMetadata>,
    selected: Query<'w, 's, &'static SelectedFolder>,
}

fn save(
    trigger: On<UiInput<ProjectSaveRequest>>,
    projects: vmux_ecs::profile::Projects,
    selection: SourceSelection,
    mut feedback: Feedback,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !selection
        .pages
        .get(event.webview)
        .is_ok_and(|page| ProjectRoute::is_page(&page.url))
        || !feedback.start(event.webview, &event.payload.request_id)
    {
        return;
    }
    let root = match projects.path() {
        Ok(root) => root.to_path_buf(),
        Err(error) => {
            feedback.finish(event.webview, &event.payload.request_id, Err(error), None);
            return;
        }
    };
    let chosen = selection
        .selected
        .get(event.webview)
        .ok()
        .filter(|selected| selected.request_id == event.payload.request_id)
        .map(|selected| selected.directory.clone());
    commands
        .spawn(OperationBundle::named("project.save"))
        .insert((
            OperationTarget::new(event.webview),
            SaveDraft {
                root,
                webview: event.webview,
                request: event.payload.clone(),
                selected: chosen,
            },
        ));
}
