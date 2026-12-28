use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_dialog::{DialogId, DialogSet, FileDialogCompleted, OpenFileDialogRequest};
use vmux_ecs::{OperationBundle, OperationState, OperationTarget, UiEvent, UiPlugin, UiStateWrite};
use vmux_path::UserHome;

use crate::event::GitRepositoryPickerRequest;
use crate::state::{GitRepositoryPicked, GitUiState};

pub(super) struct RepositoryPickerPlugin;

impl Plugin for RepositoryPickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<GitRepositoryPickerRequest>())
            .add_message::<OpenFileDialogRequest>()
            .add_message::<FileDialogCompleted>()
            .add_observer(request)
            .add_systems(Update, poll_repository_pickers.after(DialogSet::Execute));
    }
}

#[derive(Component)]
struct PendingGitRepositoryPicker {
    webview: Entity,
    dialog_id: DialogId,
}

fn request(
    trigger: On<UiEvent<GitRepositoryPickerRequest>>,
    pending: Query<&PendingGitRepositoryPicker>,
    mut open_requests: MessageWriter<OpenFileDialogRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if pending.iter().any(|picker| picker.webview == webview) {
        return;
    }
    let mut current = PathBuf::from(&trigger.event().payload.path);
    while !current.is_dir() && current.pop() {}
    let initial = if current.is_dir() {
        current
    } else {
        UserHome::current()
            .map(PathBuf::from)
            .filter(|home| home.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    };
    let entity = commands
        .spawn((
            OperationBundle::named("git.repository_picker"),
            OperationTarget::new(webview),
        ))
        .id();
    let dialog_id = DialogId(entity.to_bits());
    commands
        .entity(entity)
        .insert(PendingGitRepositoryPicker { webview, dialog_id });
    open_requests.write(OpenFileDialogRequest {
        id: dialog_id,
        title: Some("Choose Git repository".to_string()),
        directory: Some(initial),
        filters: Vec::new(),
        multiple: false,
        pick_directories: true,
    });
}

fn poll_repository_pickers(
    pending: Query<(Entity, &PendingGitRepositoryPicker, &OperationState)>,
    mut completed: MessageReader<FileDialogCompleted>,
    mut commands: Commands,
) {
    for event in completed.read() {
        for (entity, picker, _) in &pending {
            if picker.dialog_id != event.id {
                continue;
            }
            if !event.cancelled
                && event.error.is_none()
                && let Some(path) = event.paths.first()
            {
                commands.trigger(UiStateWrite::<GitUiState>::from_event(
                    picker.webview,
                    &GitRepositoryPicked {
                        path: path.to_string_lossy().into_owned(),
                    },
                ));
            }
            commands.entity(entity).despawn();
        }
    }
    for (entity, _, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_dialog::{DialogBackend, DialogPlugin, DialogTestBackend, FileDialogOutcome};
    use vmux_ecs::time::TimePlugin;
    use vmux_ecs::{OperationPlugin, UiIpcPlugin};
    use vmux_test::{RecordedUiState, UiStateRecorderPlugin};

    #[test]
    fn repository_picker_starts_at_the_nearest_existing_directory() {
        let root = tempfile::tempdir().unwrap();
        let existing = root.path().join("projects");
        std::fs::create_dir(&existing).unwrap();
        let missing = existing.join("github.com/vmux-ai/vmux");

        let mut app = App::new();
        app.insert_resource(DialogBackend::Test).add_plugins((
            TimePlugin,
            UiIpcPlugin,
            OperationPlugin,
            DialogPlugin,
            RepositoryPickerPlugin,
        ));
        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: GitRepositoryPickerRequest {
                path: missing.to_string_lossy().into_owned(),
            },
        });
        let requests = app.world().resource::<Messages<OpenFileDialogRequest>>();
        let mut reader = requests.get_cursor();
        let emitted = reader.read(requests).collect::<Vec<_>>();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].directory.as_deref(), Some(existing.as_path()));
    }

    #[test]
    fn repository_picker_publishes_selected_path_to_ui_state() {
        let mut app = App::new();
        app.insert_resource(DialogBackend::Test)
            .insert_resource(DialogTestBackend {
                open_responses: [FileDialogOutcome {
                    paths: vec![PathBuf::from("/tmp/example-repo")],
                    cancelled: false,
                    error: None,
                }]
                .into_iter()
                .collect(),
                ..Default::default()
            })
            .add_plugins((
                TimePlugin,
                UiIpcPlugin,
                OperationPlugin,
                DialogPlugin,
                RepositoryPickerPlugin,
                UiStateRecorderPlugin::<GitUiState>::default(),
            ));
        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: GitRepositoryPickerRequest {
                path: "/tmp".to_string(),
            },
        });

        app.update();
        app.update();

        let world = app.world_mut();
        let recorded = world
            .query::<&RecordedUiState<GitUiState>>()
            .single(world)
            .unwrap();
        assert_eq!(recorded.writes.len(), 1);
        assert_eq!(
            recorded
                .writes
                .iter()
                .filter(|(page, _)| *page == webview)
                .count(),
            1
        );
    }
}
