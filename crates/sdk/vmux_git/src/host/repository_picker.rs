use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWrite};
use vmux_path::UserHome;

use crate::event::RepositoryPickerRequest;
use crate::state::{RepositoryPicked, RepositoryUiState};

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RepositoryDirectoryPickRequest {
    pub webview: Entity,
    pub initial_directory: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RepositoryDirectoryPicked {
    pub webview: Entity,
    pub path: PathBuf,
}

pub(super) struct RepositoryPickerPlugin;

impl Plugin for RepositoryPickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::events::<RepositoryPickerRequest>())
            .add_message::<RepositoryDirectoryPickRequest>()
            .add_message::<RepositoryDirectoryPicked>()
            .add_observer(request)
            .add_systems(Update, publish_picked);
    }
}

fn request(
    trigger: On<UiEvent<RepositoryPickerRequest>>,
    mut pick_requests: MessageWriter<RepositoryDirectoryPickRequest>,
) {
    let webview = trigger.event().page;
    let mut current = PathBuf::from(&trigger.event().payload.path);
    while !current.is_dir() && current.pop() {}
    let initial_directory = if current.is_dir() {
        current
    } else {
        UserHome::current()
            .map(PathBuf::from)
            .filter(|home| home.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    };
    pick_requests.write(RepositoryDirectoryPickRequest {
        webview,
        initial_directory,
    });
}

fn publish_picked(mut picked: MessageReader<RepositoryDirectoryPicked>, mut commands: Commands) {
    for event in picked.read() {
        commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
            event.webview,
            &RepositoryPicked {
                path: event.path.to_string_lossy().into_owned(),
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use vmux_ecs::UiIpcPlugin;
    use vmux_ecs::time::TimePlugin;
    use vmux_test::{RecordedUiState, UiStateRecorderPlugin};

    #[test]
    fn repository_picker_starts_at_the_nearest_existing_directory() {
        let root = tempfile::tempdir().unwrap();
        let existing = root.path().join("projects");
        fs::create_dir(&existing).unwrap();
        let missing = existing.join("github.com/vmux-ai/vmux");

        let mut app = App::new();
        app.add_plugins((TimePlugin, UiIpcPlugin, RepositoryPickerPlugin));
        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: RepositoryPickerRequest {
                path: missing.to_string_lossy().into_owned(),
            },
        });
        let requests = app
            .world()
            .resource::<Messages<RepositoryDirectoryPickRequest>>();
        let mut reader = requests.get_cursor();
        let emitted = reader.read(requests).collect::<Vec<_>>();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].webview, webview);
        assert_eq!(emitted[0].initial_directory, existing);
    }

    #[test]
    fn repository_picker_publishes_selected_path_to_ui_state() {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            UiIpcPlugin,
            RepositoryPickerPlugin,
            UiStateRecorderPlugin::<RepositoryUiState>::default(),
        ));
        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().write_message(RepositoryDirectoryPicked {
            webview,
            path: PathBuf::from("/tmp/example-repo"),
        });

        app.update();

        let world = app.world_mut();
        let recorded = world
            .query::<&RecordedUiState<RepositoryUiState>>()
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
