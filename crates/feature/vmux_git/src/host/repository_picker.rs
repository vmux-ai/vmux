use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task, futures_lite::future};
use vmux_ecs::{JobWake, UiIpcEventPlugin, UiIpcInput};

use crate::event::GitRepositoryPickerRequest;
use crate::state::{GitRepositoryPicked, GitUiState};

pub(super) struct RepositoryPickerPlugin;

impl Plugin for RepositoryPickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(GitRepositoryPickerRequest,)>::default())
            .add_observer(request)
            .add_systems(Update, poll_repository_pickers);
    }
}

#[derive(Component)]
struct PendingGitRepositoryPicker {
    webview: Entity,
    task: Task<Option<PathBuf>>,
}

impl PendingGitRepositoryPicker {
    fn initial_directory(path: &Path) -> PathBuf {
        let mut current = path.to_path_buf();
        while !current.is_dir() && current.pop() {}
        if current.is_dir() {
            return current;
        }
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_dir())
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

fn request(
    trigger: On<UiIpcInput<GitRepositoryPickerRequest>>,
    pending: Query<&PendingGitRepositoryPicker>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if pending.iter().any(|picker| picker.webview == webview) {
        return;
    }
    let path = PathBuf::from(&trigger.event().payload.path);
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let initial = PendingGitRepositoryPicker::initial_directory(&path);
        let selected = rfd::AsyncFileDialog::new()
            .set_title("Choose Git repository")
            .set_directory(initial)
            .pick_folder()
            .await
            .map(|folder| folder.path().to_path_buf());
        if let Some(wake) = wake {
            wake.wake_by_ref();
        }
        selected
    });
    commands.spawn(PendingGitRepositoryPicker { webview, task });
}

fn poll_repository_pickers(
    mut pending: Query<(Entity, &mut PendingGitRepositoryPicker)>,
    mut commands: Commands,
) {
    for (entity, mut picker) in &mut pending {
        let Some(selected) = future::block_on(future::poll_once(&mut picker.task)) else {
            continue;
        };
        if let Some(path) = selected {
            commands.trigger(vmux_ecs::UiStateWrite::<GitUiState>::from_event(
                picker.webview,
                &GitRepositoryPicked {
                    path: path.to_string_lossy().into_owned(),
                },
            ));
        }
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_picker_starts_at_the_nearest_existing_directory() {
        let root = tempfile::tempdir().unwrap();
        let existing = root.path().join("projects");
        std::fs::create_dir(&existing).unwrap();
        let missing = existing.join("github.com/vmux-ai/vmux");

        assert_eq!(
            PendingGitRepositoryPicker::initial_directory(&missing),
            existing
        );
    }
}
