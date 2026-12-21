use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_path::PathIdentity;

use crate::event::{
    DiffKind, FileGitState, FileStatus, GitDiffRevealRequest, GitDiffRow, GitDiffViewport,
    GitFileStatus, GitOperationResult,
};

use super::GitUpdateSet;
use super::runtime::GitRuntime;
use editor::FileEditorPlugin;
pub(super) use scheduler::GitStatusRefresh;
use scheduler::StatusSchedulerPlugin;

mod debounce;
mod editor;
mod scheduler;

#[vmux_ecs::system_set]
enum StatusSet {
    Refresh,
    Branches,
    Dispatch,
}

pub(super) struct StatusPlugin;

impl Plugin for StatusPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GitRuntime>()
            .configure_sets(
                Update,
                (StatusSet::Refresh, StatusSet::Branches, StatusSet::Dispatch)
                    .chain()
                    .in_set(GitUpdateSet::Status),
            )
            .add_plugins((StatusSchedulerPlugin, FileEditorPlugin));
    }
}

#[derive(Component, Clone, Debug)]
pub struct FileGit {
    pub(super) document: u64,
    generation: u64,
    status_applied: bool,
    revealed_diff: super::state::GitDiffRevealRanges,
    pub(super) state: FileGitState,
}

impl FileGit {
    const DIFF_CONTEXT_LINES: usize = 3;

    pub fn new(path: impl AsRef<Path>, document: u64) -> Self {
        Self {
            document,
            generation: 0,
            status_applied: false,
            revealed_diff: Default::default(),
            state: FileGitState {
                path: path.as_ref().to_string_lossy().into_owned(),
                ..Default::default()
            },
        }
    }
}

pub struct FileGitOps<'a>(pub &'a FileGit);

impl<'a> FileGitOps<'a> {
    pub(super) fn path(&self) -> &'a Path {
        Path::new(&self.0.state.path)
    }

    pub fn has_changes(&self) -> Option<bool> {
        self.0.status_applied.then_some(self.0.state.has_diff)
    }

    pub(super) fn repo_root(&self) -> Option<PathBuf> {
        (!self.0.state.repo_root.is_empty()).then(|| PathBuf::from(&self.0.state.repo_root))
    }

    pub(super) fn identity(&self) -> (u64, u64) {
        (self.0.document, self.0.generation)
    }

    pub(super) fn accepts(&self, document: u64, revision: u64) -> bool {
        self.0.document == document && self.0.generation == revision
    }
}

#[derive(SystemParam)]
pub(super) struct FileGitStates<'w, 's> {
    pub(super) files: Query<'w, 's, &'static mut FileGit>,
}

impl FileGitStates<'_, '_> {
    const STATUS_DEBOUNCE: Duration = Duration::from_millis(120);

    pub(super) fn contains(&self, entity: Entity) -> bool {
        self.files.contains(entity)
    }

    pub(super) fn repository_matches(&self, entity: Entity, repository: &Path) -> bool {
        self.files.get(entity).is_ok_and(|file| {
            !file.state.repo_root.is_empty()
                && PathIdentity::lexical(Path::new(&file.state.repo_root))
                    == PathIdentity::lexical(repository)
        })
    }

    pub(super) fn accepts(&self, entity: Entity, document: u64, revision: u64) -> bool {
        self.files
            .get(entity)
            .is_ok_and(|file| FileGitOps(file).accepts(document, revision))
    }

    pub(super) fn accepts_diff(
        &self,
        entity: Entity,
        generation: u64,
        query: &super::diff::GitDiffQuery,
    ) -> bool {
        query.generation == generation
            && self.files.get(entity).is_ok_and(|file| {
                query
                    .file
                    .is_some_and(|id| FileGitOps(file).accepts(id.document, id.refresh))
            })
    }

    pub(super) fn schedule(
        &mut self,
        entity: Entity,
        delay: Duration,
        wake: Option<std::task::Waker>,
        discover_repository: bool,
    ) -> Option<GitStatusRefresh> {
        let mut file = self.files.get_mut(entity).ok()?;
        let raw = file.bypass_change_detection();
        Some(Self::refresh(raw, delay, wake, discover_repository))
    }

    pub(super) fn schedule_changed(
        &mut self,
        entity: Entity,
        wake: Option<std::task::Waker>,
    ) -> Option<GitStatusRefresh> {
        self.schedule(entity, Self::STATUS_DEBOUNCE, wake, true)
    }

    pub(super) fn apply_status(&mut self, entity: Entity, event: GitFileStatus) {
        let Ok(mut file) = self.files.get_mut(entity) else {
            return;
        };
        if event.path != file.state.path {
            return;
        }
        let repository_changed = file.state.repo_root != event.repo_root;
        let branch_changed = file.state.branch != event.branch;
        file.status_applied = true;
        file.state.repo_root = event.repo_root;
        file.state.has_diff = matches!(
            event.file_status,
            FileStatus::Modified
                | FileStatus::Staged
                | FileStatus::StagedModified
                | FileStatus::Conflicted
                | FileStatus::Deleted
        );
        file.state.branch = event.branch;
        let stale_branch = !file.state.branches.is_empty()
            && !file
                .state
                .branches
                .iter()
                .any(|b| b.name == file.state.branch);
        if repository_changed || branch_changed || stale_branch {
            file.state.branches.clear();
            file.state.branches_loaded = false;
            file.state.branches_loading = false;
        }
        file.state.ahead = event.ahead;
        file.state.behind = event.behind;
        file.state.staged_count = event.staged_count;
        file.state.message.clear();
        if !file.state.has_diff {
            Self::clear_diff(&mut file);
        }
    }

    pub(super) fn apply_result(
        &mut self,
        entity: Entity,
        event: GitOperationResult,
        wake: Option<std::task::Waker>,
    ) -> Option<GitStatusRefresh> {
        let Ok(mut file) = self.files.get_mut(entity) else {
            return None;
        };
        if event.operation == "commit" {
            if event.ok && file.state.commit_message.trim() == file.state.commit_pending {
                file.state.commit_message.clear();
            }
            file.state.commit_pending.clear();
        }
        file.state.message = if event.ok {
            String::new()
        } else {
            event.message.clone()
        };
        file.state.result = Some(event);
        file.state.result_sequence = file.state.result_sequence.wrapping_add(1).max(1);
        Some(Self::refresh(&mut file, Duration::ZERO, wake, true))
    }

    pub(super) fn apply_error(&mut self, entity: Entity, message: String) {
        if let Ok(mut file) = self.files.get_mut(entity) {
            file.state.message = message;
        }
    }

    pub(super) fn fail_diff(&mut self, entity: Entity, generation: u64, message: String) {
        let Ok(mut file) = self.files.get_mut(entity) else {
            return;
        };
        file.state.diff_loading = false;
        file.state.diff_rows.clear();
        file.state.diff_viewport = Some(GitDiffViewport {
            generation,
            revision: 0,
            first_line: 0,
            total_lines: 0,
            has_more: false,
            lines: Vec::new(),
            markers: Vec::new(),
            error: message,
        });
    }

    pub(super) fn start_diff(&mut self, entity: Entity, target_changed: bool) {
        let Ok(mut file) = self.files.get_mut(entity) else {
            return;
        };
        file.state.diff_loading = target_changed || file.state.diff_viewport.is_none();
        if target_changed {
            Self::clear_diff(&mut file);
            file.state.diff_loading = true;
        }
    }

    pub(super) fn apply_diff(&mut self, entity: Entity, event: GitDiffViewport) {
        if let Ok(mut file) = self.files.get_mut(entity) {
            file.state.diff_loading = false;
            file.state.diff_viewport = Some(event);
            file.revealed_diff.0.clear();
            Self::project_diff(&mut file);
        }
    }

    pub(super) fn reveal_diff(&mut self, entity: Entity, request: &GitDiffRevealRequest) -> bool {
        let Ok(mut file) = self.files.get_mut(entity) else {
            return false;
        };
        let Ok(next) = super::state::GitDiffRevealRanges::try_from((
            &file.revealed_diff,
            file.state.diff_viewport.as_ref(),
            file.state.diff_rows.as_slice(),
            request,
        )) else {
            return false;
        };
        file.revealed_diff = next;
        Self::project_diff(&mut file);
        true
    }

    pub(super) fn settle(
        &mut self,
        entity: Entity,
        revision: u64,
        discover_repository: bool,
    ) -> Option<(PathBuf, u64, Option<PathBuf>)> {
        let Ok(mut file) = self.files.get_mut(entity) else {
            return None;
        };
        if file.generation != revision {
            return None;
        }
        file.state.refresh_revision = file.state.refresh_revision.wrapping_add(1).max(1);
        let root = (!discover_repository)
            .then(|| FileGitOps(&file).repo_root())
            .flatten();
        Some((PathBuf::from(&file.state.path), file.document, root))
    }

    fn refresh(
        file: &mut FileGit,
        delay: Duration,
        wake: Option<std::task::Waker>,
        discover_repository: bool,
    ) -> GitStatusRefresh {
        file.generation = file.generation.wrapping_add(1).max(1);
        GitStatusRefresh {
            revision: file.generation,
            due: Instant::now() + delay,
            wake,
            discover_repository,
        }
    }

    fn clear_diff(file: &mut FileGit) {
        file.state.diff_loading = false;
        file.state.diff_viewport = None;
        file.state.diff_rows.clear();
        file.revealed_diff.0.clear();
    }

    fn project_diff(file: &mut FileGit) {
        file.state.diff_rows = ProjectedFileDiff::from((
            file.state.diff_viewport.as_ref(),
            file.revealed_diff.0.as_slice(),
        ))
        .0;
    }
}

struct ProjectedFileDiff(Vec<GitDiffRow>);

impl From<(Option<&GitDiffViewport>, &[(usize, usize)])> for ProjectedFileDiff {
    fn from((viewport, revealed): (Option<&GitDiffViewport>, &[(usize, usize)])) -> Self {
        let Some(viewport) = viewport else {
            return Self(Vec::new());
        };
        let lines = &viewport.lines;
        let mut visible = vec![false; lines.len()];
        for (index, line) in lines.iter().enumerate() {
            if matches!(line.kind, DiffKind::Context) {
                continue;
            }
            let start = index.saturating_sub(FileGit::DIFF_CONTEXT_LINES);
            let end = (index + FileGit::DIFF_CONTEXT_LINES + 1).min(lines.len());
            visible[start..end].fill(true);
        }
        for (start, end) in revealed {
            let start = (*start).min(lines.len());
            let end = (*end).min(lines.len());
            if start < end {
                visible[start..end].fill(true);
            }
        }
        let mut rows = Vec::new();
        let mut index = 0;
        while index < lines.len() {
            if visible[index] {
                rows.push(GitDiffRow::Line(index as u32));
                index += 1;
                continue;
            }
            let start = index;
            while index < lines.len() && !visible[index] {
                index += 1;
            }
            let hidden = index - start;
            let chunk = GitDiffRevealRequest::CHUNK as usize;
            let (reveal_start, reveal_end) = if hidden <= chunk {
                (start, index)
            } else if start == 0 {
                (index - chunk, index)
            } else {
                (start, start + chunk)
            };
            rows.push(GitDiffRow::Gap {
                start: start as u32,
                end: index as u32,
                reveal_start: reveal_start as u32,
                reveal_end: reveal_end as u32,
            });
        }
        Self(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::GitDiffSource;
    use crate::host::repository::test_repo;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_api::{UiEventPermissions, UiState as _};
    use vmux_ecs::FileUiStateUpdates;
    use vmux_ecs::event::FileUiState;

    #[derive(Resource, Default)]
    struct Emitted(Vec<FileUiState>);

    #[derive(Resource)]
    struct TestDiff(Option<GitDiffViewport>);

    #[derive(Message)]
    struct TestReveal {
        entity: Entity,
        start: u32,
        end: u32,
    }

    impl Emitted {
        fn record(trigger: On<vmux_ecs::UiEmitEvent>, mut emitted: ResMut<Self>) {
            if trigger.event().id != FileUiState::id() {
                return;
            }
            trigger.event().receipt.mark_delivered();
            let frame = rkyv::from_bytes::<
                UiStateFrame<FileUiState, <FileUiState as vmux_api::UiState>::Update>,
                rkyv::rancor::Error,
            >(vmux_ecs::UiEmitEventOps(trigger.event()).payload())
            .unwrap();
            let previous = emitted.0.pop();
            let state = match frame {
                UiStateFrame::Snapshot(state) => state,
                UiStateFrame::Updates(updates) => FileUiState::from_updates(previous, updates),
            };
            emitted.0.push(state);
        }
    }

    fn project_test_diff(
        entities: Query<Entity, With<FileGit>>,
        mut files: FileGitStates,
        mut diff: ResMut<TestDiff>,
    ) {
        let Some(diff) = diff.0.take() else {
            return;
        };
        for entity in &entities {
            files.apply_diff(entity, diff.clone());
        }
    }

    fn reveal_test_diff(mut requests: MessageReader<TestReveal>, mut files: FileGitStates) {
        for request in requests.read() {
            files.reveal_diff(
                request.entity,
                &GitDiffRevealRequest {
                    generation: 1,
                    revision: 1,
                    start: request.start,
                    end: request.end,
                },
            );
        }
    }

    #[test]
    fn status_task_batches_repository_paths_and_preserves_dirty_buffers() {
        let repo = test_repo::init();
        let first = test_repo::write(repo.path(), "a.txt", "one\n");
        let second = test_repo::write(repo.path(), "b.txt", "two\n");
        test_repo::run(repo.path(), &["add", "a.txt", "b.txt"]);
        test_repo::run(repo.path(), &["commit", "-qm", "init"]);
        let mut app = App::new();
        app.add_plugins(StatusPlugin);
        let first_webview = app
            .world_mut()
            .spawn((
                FileGit::new(&first, 3),
                GitDiffSource {
                    content: String::new(),
                    dirty: true,
                },
            ))
            .id();
        let second_webview = app
            .world_mut()
            .spawn((FileGit::new(&second, 5), GitDiffSource::default()))
            .id();

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            app.update();
            let first = app.world().get::<FileGit>(first_webview).unwrap();
            let second = app.world().get::<FileGit>(second_webview).unwrap();
            if first.state.has_diff
                && !first.state.branch.is_empty()
                && !second.state.branch.is_empty()
            {
                assert!(first.state.has_diff);
                assert!(!second.state.has_diff);
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("Git status batch did not complete");
    }

    #[test]
    fn status_result_is_bound_to_document_and_refresh_revision() {
        let mut file = FileGit::new("/repo/a.rs", 7);
        file.generation = 9;

        assert!(FileGitOps(&file).accepts(7, 9));
        assert!(!FileGitOps(&file).accepts(8, 9));
        assert!(!FileGitOps(&file).accepts(7, 10));
    }

    #[test]
    fn file_diff_projection_is_published_with_file_state() {
        let mut lines = Vec::new();
        for number in 1..=20 {
            lines.push(crate::event::DiffLine {
                kind: DiffKind::Context,
                old_no: Some(number),
                new_no: Some(number),
                hunk: None,
                spans: Vec::new(),
            });
        }
        lines[9].kind = DiffKind::Add;
        let mut app = App::new();
        app.insert_resource(TestDiff(Some(GitDiffViewport {
            generation: 1,
            revision: 1,
            first_line: 0,
            total_lines: 20,
            has_more: false,
            lines,
            markers: Vec::new(),
            error: String::new(),
        })))
        .add_message::<TestReveal>()
        .add_systems(Update, (project_test_diff, reveal_test_diff).chain());
        let entity = app.world_mut().spawn(FileGit::new("/repo/a.rs", 7)).id();
        app.update();
        assert_eq!(
            app.world()
                .get::<FileGit>(entity)
                .unwrap()
                .state
                .diff_rows
                .first(),
            Some(&GitDiffRow::Gap {
                start: 0,
                end: 6,
                reveal_start: 0,
                reveal_end: 6,
            })
        );
        assert!(
            app.world()
                .get::<FileGit>(entity)
                .unwrap()
                .state
                .diff_rows
                .contains(&GitDiffRow::Line(9))
        );
        app.world_mut().write_message(TestReveal {
            entity,
            start: 0,
            end: 6,
        });
        app.update();
        let file = app.world().get::<FileGit>(entity).unwrap();
        assert!(file.state.diff_rows.contains(&GitDiffRow::Line(0)));
    }

    #[test]
    fn file_git_component_publishes_host_owned_status() {
        let repo = test_repo::init();
        let file = test_repo::write(repo.path(), "a.txt", "one\n");
        test_repo::run(repo.path(), &["add", "a.txt"]);
        test_repo::run(repo.path(), &["commit", "-qm", "init"]);
        test_repo::write(repo.path(), "a.txt", "two\n");

        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiStatePlugin::<FileUiState>::default(),
            StatusPlugin,
        ))
        .init_resource::<Emitted>()
        .add_observer(Emitted::record);
        let _entity = app
            .world_mut()
            .spawn((
                FileUiStateUpdates::default(),
                FileGit::new(&file, 1),
                GitDiffSource::default(),
                vmux_ecs::PageMetadata {
                    url: format!("file://{}", file.to_string_lossy()),
                    ..Default::default()
                },
                vmux_ecs::UiIpcReady,
                vmux_ecs::UiIpcGeneration(1),
                vmux_ecs::UiIpcNavigationRevision(1),
                vmux_ecs::UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "file://",
            owns_subtree: true,
            permissions: &[FileUiState::PERMISSION],
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            app.update();
            let published = app.world().resource::<Emitted>().0.iter().any(|state| {
                state
                    .git
                    .git_state
                    .as_ref()
                    .is_some_and(|state| state.path == file.to_string_lossy() && state.has_diff)
            });
            if published {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("file git status did not publish");
    }
}
