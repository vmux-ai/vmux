use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::UiInput;
use vmux_ecs::{Operation, OperationTarget};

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
    proxy: Option<Res<EventLoopProxyWrapper>>,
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
    let directory = event.payload.directory.clone();
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let task = IoTaskPool::get().spawn(async move {
        let mut dialog =
            rfd::AsyncFileDialog::new().set_title(vmux_ui::i18n::translate("project-import"));
        if !directory.is_empty() {
            dialog = dialog.set_directory(directory);
        }
        let result = match dialog.pick_folder().await {
            Some(folder) => folder
                .path()
                .canonicalize()
                .map(Some)
                .map_err(|error| error.to_string()),
            None => Ok(None),
        };
        if let Some(wake) = wake {
            let _ = wake.send_event(WinitUserEvent::WakeUp);
        }
        result
    });
    commands.spawn(FolderTask {
        webview: event.webview,
        request_id: event.payload.request_id.clone(),
        task,
    });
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
        .spawn(Operation::bundle("project.save").unwrap())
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
