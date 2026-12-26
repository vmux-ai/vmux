use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationState, OperationTarget, UiEvent, UiPlugin};
use vmux_window::dialog::{FolderPickOutcome, FolderPickSpec, NativeDialogPlugin, NativeDialogSet};

use vmux_git::event::GitRepositoryPickerRequest;
use vmux_git::state::{GitRepositoryPicked, GitUiState};

pub(super) struct RepositoryPickerPlugin;

impl Plugin for RepositoryPickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            NativeDialogPlugin,
            UiPlugin::events::<GitRepositoryPickerRequest>(),
        ))
        .add_observer(request)
        .add_systems(
            Update,
            poll_repository_pickers.after(NativeDialogSet::Collect),
        );
    }
}

#[derive(Component)]
struct PendingGitRepositoryPicker {
    webview: Entity,
}

struct PickerDirectory<'a>(&'a Path);

impl PickerDirectory<'_> {
    fn initial_directory(&self) -> PathBuf {
        let mut current = self.0.to_path_buf();
        while !current.is_dir() && current.pop() {}
        if current.is_dir() {
            return current;
        }
        vmux_path::UserHome::current()
            .map(PathBuf::from)
            .filter(|home| home.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

fn request(
    trigger: On<UiEvent<GitRepositoryPickerRequest>>,
    pending: Query<&PendingGitRepositoryPicker>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if pending.iter().any(|picker| picker.webview == webview) {
        return;
    }
    let path = PathBuf::from(&trigger.event().payload.path);
    let initial = PickerDirectory(&path).initial_directory();
    commands.spawn((
        OperationBundle::named("git.repository_picker"),
        OperationTarget::new(webview),
        PendingGitRepositoryPicker { webview },
        FolderPickSpec::default()
            .titled("Choose Git repository")
            .in_directory(initial),
    ));
}

fn poll_repository_pickers(
    pending: Query<(
        Entity,
        &PendingGitRepositoryPicker,
        Option<&FolderPickOutcome>,
        &OperationState,
    )>,
    mut commands: Commands,
) {
    for (entity, picker, result, state) in &pending {
        if *state == OperationState::Canceled {
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(result) = result {
            if let Some(path) = &result.0 {
                commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                    picker.webview,
                    &GitRepositoryPicked {
                        path: path.to_string_lossy().into_owned(),
                    },
                ));
            }
            commands.entity(entity).despawn();
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_test::{RecordedUiState, UiStateRecorderPlugin};

    #[test]
    fn repository_picker_starts_at_the_nearest_existing_directory() {
        let root = tempfile::tempdir().unwrap();
        let existing = root.path().join("projects");
        std::fs::create_dir(&existing).unwrap();
        let missing = existing.join("github.com/vmux-ai/vmux");

        assert_eq!(PickerDirectory(&missing).initial_directory(), existing);
    }

    #[test]
    fn repository_picker_publishes_selected_path_to_ui_state() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::OperationPlugin,
            RepositoryPickerPlugin,
            UiStateRecorderPlugin::<GitUiState>::default(),
        ));
        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().spawn((
            OperationBundle::named("git.repository_picker").running(),
            OperationTarget::new(webview),
            PendingGitRepositoryPicker { webview },
            FolderPickOutcome(Some(PathBuf::from("/tmp/example-repo"))),
        ));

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
