use std::path::{Path, PathBuf};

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

struct RepoEntryPath<'a>(&'a Path);

impl RepoEntryPath<'_> {
    fn resolve(&self, candidate: &Path) -> Option<PathBuf> {
        if candidate
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return None;
        }
        let full = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.0.join(candidate)
        };
        let leaf = full.file_name()?;
        let parent = full.parent()?;
        let scoped_parent = ScopedPath::resolve(self.0, parent).ok()?;
        Some(PathBuf::from(scoped_parent).join(leaf))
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
        FileStatus, GitFileEntry, GitRepositoryRequest, GitRepositorySnapshot, GitStageRequest,
    };
    use crate::host::job::StageJob;
    use crate::host::job_runner::GitJob;
    use crate::host::repository::{GitRepository, test_repo};
    use crate::state::GitPageControllerState;
    use vmux_ecs::UiEvent;

    fn page(app: &mut App, root: &std::path::Path, file: &std::path::Path) -> Entity {
        let request = GitRepositoryRequest::at(root.to_string_lossy().into_owned());
        let mut repository = GitRepositorySnapshot::loading(&request);
        repository.repo_root = root.to_string_lossy().into_owned();
        repository.path.clone_from(&repository.repo_root);
        repository.files.push(GitFileEntry {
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
                    snapshot: crate::state::GitPageSnapshot {
                        workspace: repository.repo_root.clone(),
                        repository: Some(repository),
                        loading: false,
                        ..Default::default()
                    },
                },
                GitPageControllerState {
                    selected_abs_path: file.to_string_lossy().into_owned(),
                    operations: crate::state::GitOperationEligibility {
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
            payload: GitStageRequest {
                repo_root: "/tmp/untrusted".to_string(),
                path: file.to_string_lossy().into_owned(),
                path_bytes: Vec::new(),
            },
        });
        app.update();

        let mut jobs = app
            .world_mut()
            .query_filtered::<(&GitRepository, &StageJob), With<GitJob>>();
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
            payload: GitStageRequest {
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
            payload: GitStageRequest {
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
