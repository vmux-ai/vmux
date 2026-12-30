use std::path::{Component, Path, PathBuf};

use bevy_app::{App, Plugin};
#[cfg(test)]
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_path::PathIdentity;
use vmux_path::ScopedPath;

use operations::OperationChangesPlugin;
use working_tree::WorkingTreeChangesPlugin;

mod operations;
mod working_tree;

struct RepoEntryPath(PathBuf);

impl TryFrom<(&Path, &Path)> for RepoEntryPath {
    type Error = ();

    fn try_from((root, candidate): (&Path, &Path)) -> Result<Self, Self::Error> {
        if candidate
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(());
        }
        let full = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            root.join(candidate)
        };
        let leaf = full.file_name().ok_or(())?;
        let parent = full.parent().ok_or(())?;
        let scoped_parent = ScopedPath::resolve(root, parent).map_err(|_| ())?;
        Ok(Self(PathBuf::from(scoped_parent).join(leaf)))
    }
}

pub(super) struct ChangesPlugin;

impl Plugin for ChangesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((WorkingTreeChangesPlugin, OperationChangesPlugin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{
        FileEntry, FileStatus, RepositoryRequest, RepositorySnapshot, StageRequest,
    };
    use crate::host::job::StageJob;
    use crate::host::job_runner::GitJob;
    use crate::host::repository::{Repository, test_repo};
    use crate::state::PageControllerState;
    use vmux_ecs::UiEvent;

    fn page(app: &mut App, root: &Path, file: &Path) -> Entity {
        let request = RepositoryRequest::at(root.to_string_lossy().into_owned());
        let mut repository = RepositorySnapshot::loading(&request);
        repository.repo_root = root.to_string_lossy().into_owned();
        repository.path.clone_from(&repository.repo_root);
        repository.files.push(FileEntry {
            path: file.to_string_lossy().into_owned(),
            path_bytes: Vec::new(),
            previous_path: None,
            previous_path_bytes: None,
            status: FileStatus::Modified,
            staged: false,
            unstaged: true,
        });
        app.world_mut()
            .spawn((
                super::super::state::GitState {
                    snapshot: crate::state::PageSnapshot {
                        workspace: repository.repo_root.clone(),
                        repository: Some(repository),
                        loading: false,
                        ..Default::default()
                    },
                },
                PageControllerState {
                    selected_abs_path: file.to_string_lossy().into_owned(),
                    operations: crate::state::OperationEligibility {
                        toggle_stage: true,
                        discard: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ))
            .id()
    }

    #[test]
    fn file_mutation_uses_the_host_repository_root() {
        let repository = test_repo::init();
        let file = test_repo::write(repository.path(), "a.txt", "one\n");
        let root = repository.path().to_path_buf();
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, ChangesPlugin));
        let webview = page(&mut app, repository.path(), &file);

        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: StageRequest {
                repo_root: "/tmp/untrusted".to_string(),
                path: file.to_string_lossy().into_owned(),
                path_bytes: Vec::new(),
            },
        });
        app.update();

        let mut jobs = app
            .world_mut()
            .query_filtered::<(&Repository, &StageJob), With<GitJob>>();
        let (job_repository, job) = jobs.single(app.world()).unwrap();
        assert_eq!(
            PathIdentity::resolve(&job_repository.0),
            PathIdentity::resolve(root)
        );
        assert_eq!(
            PathIdentity::resolve(&job.path),
            PathIdentity::resolve(&file)
        );
    }

    #[test]
    fn file_mutation_rejects_paths_outside_the_host_repository() {
        let repository = test_repo::init();
        let file = test_repo::write(repository.path(), "a.txt", "one\n");
        let outside = tempfile::NamedTempFile::new().unwrap();
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, ChangesPlugin));
        let webview = page(&mut app, repository.path(), &file);

        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: StageRequest {
                repo_root: repository.path().to_string_lossy().into_owned(),
                path: outside.path().to_string_lossy().into_owned(),
                path_bytes: Vec::new(),
            },
        });
        app.update();

        let mut jobs = app.world_mut().query_filtered::<Entity, With<StageJob>>();
        assert_eq!(jobs.iter(app.world()).count(), 0);
    }

    #[test]
    fn file_mutation_rejects_a_revalidating_page() {
        let repository = test_repo::init();
        let file = test_repo::write(repository.path(), "a.txt", "one\n");
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, ChangesPlugin));
        let webview = page(&mut app, repository.path(), &file);
        app.world_mut()
            .get_mut::<super::super::state::GitState>(webview)
            .unwrap()
            .snapshot
            .loading = true;

        app.world_mut().trigger(UiEvent {
            page: webview,
            payload: StageRequest {
                repo_root: repository.path().to_string_lossy().into_owned(),
                path: file.to_string_lossy().into_owned(),
                path_bytes: Vec::new(),
            },
        });
        app.update();

        let mut jobs = app.world_mut().query_filtered::<&StageJob, With<GitJob>>();
        assert_eq!(jobs.iter(app.world()).count(), 0);
    }
}
