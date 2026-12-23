use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
#[cfg(test)]
use vmux_path::PathIdentity;
use vmux_path::ScopedPath;

use crate::state::GitPageControllerState;

#[cfg(test)]
use super::repository::RepositoryExt;
use super::repository::RequestPath;
use operations::OperationChangesPlugin;
use working_tree::WorkingTreeChangesPlugin;

mod operations;
mod working_tree;

#[derive(SystemParam)]
pub(super) struct MutationAuthority<'w, 's> {
    pages: Query<
        'w,
        's,
        (
            &'static super::state::GitState,
            &'static GitPageControllerState,
        ),
    >,
    files: Query<'w, 's, &'static super::status::FileGit>,
}

impl MutationAuthority<'_, '_> {
    fn root(&self, entity: Entity) -> Option<PathBuf> {
        if let Ok((state, _)) = self.pages.get(entity) {
            if state.snapshot.loading {
                return None;
            }
            return state
                .snapshot
                .repository
                .as_ref()
                .map(|repository| PathBuf::from(&repository.repo_root));
        }
        let file = self.files.get(entity).ok()?;
        (!file.state.repo_root.is_empty()).then(|| PathBuf::from(&file.state.repo_root))
    }

    fn page(&self, entity: Entity) -> Option<(&super::state::GitState, &GitPageControllerState)> {
        let (state, controller) = self.pages.get(entity).ok()?;
        (!state.snapshot.loading).then_some((state, controller))
    }

    fn stage_file(
        &self,
        entity: Entity,
        display: &str,
        bytes: &[u8],
    ) -> Option<(PathBuf, PathBuf)> {
        self.resolve_file(
            entity,
            display,
            bytes,
            |entry| entry.staged || entry.unstaged,
            |controller| controller.operations.toggle_stage,
        )
    }

    fn discard_file(
        &self,
        entity: Entity,
        display: &str,
        bytes: &[u8],
    ) -> Option<(PathBuf, PathBuf)> {
        self.resolve_file(
            entity,
            display,
            bytes,
            |entry| entry.can_discard(),
            |controller| controller.operations.discard,
        )
    }

    fn resolve_file(
        &self,
        entity: Entity,
        display: &str,
        bytes: &[u8],
        entry_eligible: impl FnOnce(&crate::event::GitFileEntry) -> bool,
        selected_eligible: impl FnOnce(&GitPageControllerState) -> bool,
    ) -> Option<(PathBuf, PathBuf)> {
        let root = self.root(entity)?;
        let requested = RequestPath::new(display, bytes).resolve(&root);
        let path = RepoEntryPath(&root).resolve(&requested)?;
        if let Ok(file) = self.files.get(entity) {
            let file_path = RepoEntryPath(&root).resolve(Path::new(&file.state.path))?;
            return (file_path == path).then_some((root, path));
        }
        let (state, controller) = self.pages.get(entity).ok()?;
        let repository = state.snapshot.repository.as_ref()?;
        if let Some(entry) = repository.files.iter().find(|entry| {
            RepoEntryPath(&root)
                .resolve(&RequestPath::new(&entry.path, &entry.path_bytes).resolve(&root))
                .is_some_and(|candidate| candidate == path)
        }) {
            return entry_eligible(entry).then_some((root, path));
        }
        if !selected_eligible(controller) {
            return None;
        }
        let selected = !controller.selected_abs_path.is_empty()
            && RepoEntryPath(&root)
                .resolve(Path::new(&controller.selected_abs_path))
                .is_some_and(|candidate| candidate == path);
        selected.then_some((root, path))
    }
}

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
            PathIdentity::resolve(job_repository.path()),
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
