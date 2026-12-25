use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationBundle, OperationTarget, UiEvent};
use vmux_project::ProjectRoute;
use vmux_project::contract::{ProjectFolderPickRequest, ProjectSaveRequest};
use vmux_window::dialog::FolderPickRequest;

use super::{Feedback, FolderTask, SaveDraft, SelectedFolder};

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(pick).add_observer(save);
    }
}

fn pick(
    trigger: On<UiEvent<ProjectFolderPickRequest>>,
    pages: Query<&vmux_ecs::PageMetadata>,
    mut feedback: Feedback,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages
        .get(event.page)
        .is_ok_and(|page| ProjectRoute(&page.url).is_page())
        || !feedback.start(event.page, &event.payload.request_id)
    {
        return;
    }
    let mut request = FolderPickRequest::default().titled(vmux_i18n::translate("project-import"));
    if !event.payload.directory.is_empty() {
        request = request.in_directory(event.payload.directory.clone());
    }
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

#[derive(SystemParam)]
struct SourceSelection<'w, 's> {
    pages: Query<'w, 's, &'static vmux_ecs::PageMetadata>,
    selected: Query<'w, 's, &'static SelectedFolder>,
}

fn save(
    trigger: On<UiEvent<ProjectSaveRequest>>,
    projects: vmux_ecs::profile::Projects,
    selection: SourceSelection,
    mut feedback: Feedback,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !selection
        .pages
        .get(event.page)
        .is_ok_and(|page| ProjectRoute(&page.url).is_page())
        || !feedback.start(event.page, &event.payload.request_id)
    {
        return;
    }
    let root = match projects.path() {
        Ok(root) => root.to_path_buf(),
        Err(error) => {
            feedback.finish(
                event.page,
                &event.payload.request_id,
                Err(error.to_string()),
                None,
            );
            return;
        }
    };
    let chosen = selection
        .selected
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
