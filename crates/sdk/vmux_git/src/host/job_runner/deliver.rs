use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::super::state::GitState;
use super::JobPhaseSet;

mod operations;
mod outputs;

#[derive(Component)]
pub(super) struct ClearFetching;

pub(super) struct DeliverPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DeliverPhase {
    Outputs,
    Finalize,
}

impl Plugin for DeliverPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (DeliverPhase::Outputs, DeliverPhase::Finalize)
                .chain()
                .in_set(JobPhaseSet::Deliver),
        )
        .add_plugins((
            outputs::DeliverOutputsPlugin,
            operations::DeliverOperationsPlugin,
        ))
        .add_systems(Update, clear_fetching.in_set(DeliverPhase::Finalize));
    }
}

fn clear_fetching(
    mut states: Query<(Entity, &mut GitState, Has<ClearFetching>)>,
    mut commands: Commands,
) {
    for (entity, mut state, forced) in &mut states {
        if forced {
            state.snapshot.fetching = false;
            commands.entity(entity).remove::<ClearFetching>();
        } else if state.snapshot.fetching && state.snapshot.repository.is_none() {
            state.snapshot.fetching = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::super::super::diff::{FileDiffIdentity, GitDiffQuery, GitDiffTarget};
    use super::super::super::job::{CommitJob, DiffJob, DiffScope};
    use super::super::super::repository::{Repository, RepositorySnapshot, RepositorySummary};
    use super::super::super::status::FileGit;
    use super::super::{DiffOutput, FailureOutput, GitJob};
    use super::*;
    use crate::event::{GitDiffViewport, GitOperationError};
    use crate::state::PageControllerState;

    #[test]
    fn failure_outputs_clear_diff_query_loading_and_commit_pending() {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        let repo_root = dir.path().canonicalize().unwrap();
        let snapshot = RepositorySummary::try_from(RepositorySnapshot(&repo_root))
            .unwrap()
            .snapshot;

        let mut app = App::new();
        app.add_plugins(DeliverPlugin);
        let mut state = GitState::default();
        state.snapshot.repository = Some(snapshot);
        let page = app
            .world_mut()
            .spawn((
                state,
                PageControllerState {
                    commit_pending: "feat: wip".to_string(),
                    ..Default::default()
                },
                GitDiffQuery::for_test_loading(7),
            ))
            .id();
        app.world_mut().spawn((
            GitJob { webview: page },
            Repository::from(repo_root.clone()),
            DiffJob {
                path: repo_root.join("file.rs"),
                scope: DiffScope::FILE,
                branch_paths: Vec::new(),
                cached_source: None,
                branch_source: PathBuf::new(),
                branch_merge_base: String::new(),
                branch_top_line: 0,
                branch_has_more: false,
                generation: 7,
                top_line: 0,
                rows: 100,
                content: None,
            },
            FailureOutput(GitOperationError {
                message: "worker panic".to_string(),
            }),
        ));
        app.world_mut().spawn((
            GitJob { webview: page },
            Repository::from(PathBuf::from("/tmp/other-repo")),
            CommitJob {
                path: PathBuf::from("/tmp/other-repo"),
                message: "feat: wip".to_string(),
            },
            FailureOutput(GitOperationError {
                message: "commit worker panic".to_string(),
            }),
        ));

        app.update();

        assert!(!app.world().get::<GitDiffQuery>(page).unwrap().loading);
        assert!(
            app.world()
                .get::<PageControllerState>(page)
                .unwrap()
                .commit_pending
                .is_empty()
        );
    }

    #[test]
    fn file_diff_query_rejects_previous_document_and_refresh() {
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let mut app = App::new();
        app.add_plugins(DeliverPlugin);
        let entity = app
            .world_mut()
            .spawn((
                FileGit::from(("/repo/a.rs", 7)),
                GitDiffQuery {
                    target: GitDiffTarget {
                        repo_root: "/repo".into(),
                        path: "/repo/a.rs".into(),
                        path_bytes: Vec::new(),
                        scope: DiffScope::FILE,
                    },
                    generation: 3,
                    revision: 0,
                    file: Some(FileDiffIdentity {
                        document: 7,
                        refresh: 1,
                    }),
                    page_revision: None,
                    cached_source: None,
                    loading: true,
                },
            ))
            .id();
        app.world_mut().spawn((
            GitJob { webview: entity },
            DiffOutput {
                viewport: GitDiffViewport {
                    generation: 3,
                    revision: 1,
                    first_line: 0,
                    total_lines: 0,
                    has_more: false,
                    lines: Vec::new(),
                    markers: Vec::new(),
                    error: String::new(),
                },
                branch_paths: Vec::new(),
                source: None,
                branch_top_line: 0,
                branch_page_complete: false,
            },
        ));
        app.update();
        assert!(
            app.world()
                .get::<FileGit>(entity)
                .unwrap()
                .state
                .diff_viewport
                .is_none()
        );

        app.world_mut()
            .get_mut::<GitDiffQuery>(entity)
            .unwrap()
            .file
            .as_mut()
            .unwrap()
            .refresh = 0;
        app.world_mut().spawn((
            GitJob { webview: entity },
            DiffOutput {
                viewport: GitDiffViewport {
                    generation: 3,
                    revision: 1,
                    first_line: 0,
                    total_lines: 0,
                    has_more: false,
                    lines: Vec::new(),
                    markers: Vec::new(),
                    error: String::new(),
                },
                branch_paths: Vec::new(),
                source: None,
                branch_top_line: 0,
                branch_page_complete: false,
            },
        ));
        app.update();
        assert!(
            app.world()
                .get::<FileGit>(entity)
                .unwrap()
                .state
                .diff_viewport
                .is_some()
        );
    }
}
