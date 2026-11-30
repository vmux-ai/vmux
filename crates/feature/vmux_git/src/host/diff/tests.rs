use std::path::PathBuf;
use std::sync::Arc;

use bevy::prelude::*;
use bevy_cef::prelude::UiInput;

use crate::event::{
    DiffKind, DiffLine, GitDiffNextRequest, GitDiffSeekRequest, GitDiffViewport, StyledSpan,
};
use crate::host::job::{DiffJob, DiffScope};
use crate::host::repository::{BranchFilesCatalog, DiffSource};
use crate::state::{GitPageControllerState, GitUiState};

use super::branch_files::GitBranchFilesQuery;
use super::requests::{GitDiffQuery, PrefetchBudget};
use super::{
    BranchDiffContinuation, BranchDiffCursor, BranchDiffPriority, BranchDiffs, DiffPlugin,
};

mod branch;
mod targets;

struct BranchReads {
    app: App,
    page: Entity,
}

impl BranchReads {
    fn line(kind: DiffKind, no: u32) -> DiffLine {
        DiffLine {
            kind,
            old_no: Some(no),
            new_no: Some(no),
            hunk: None,
            spans: Vec::<StyledSpan>::new(),
        }
    }

    fn new() -> Self {
        let paths = (0..5)
            .map(|index| format!("file-{index}.rs").into_bytes())
            .collect();
        Self::with_paths(paths, true)
    }

    fn with_paths(paths: Vec<Vec<u8>>, seed_partial_first: bool) -> Self {
        let catalog = BranchFilesCatalog::for_paths(paths);
        let mut cursor = BranchDiffCursor::new(catalog.clone());
        let mut priority = BranchDiffPriority::default();
        let mut first_paths = Vec::new();
        if seed_partial_first {
            let (initial, _) = cursor.take_initial(&mut priority);
            first_paths = initial;
        }
        let mut query = GitDiffQuery::for_test(1);
        query.target.path = PathBuf::new();
        query.target.scope = DiffScope::branch("feature".to_string());
        query.page_revision = Some(1);
        query.revision = 4;
        let request = crate::event::GitRepositoryRequest::project(
            "/repo".to_string(),
            "repo".to_string(),
            "feature".to_string(),
        );
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            vmux_ecs::UiStatePlugin::<GitUiState>::default(),
            DiffPlugin,
        ));
        let page = app
            .world_mut()
            .spawn((
                vmux_ecs::PageMetadata {
                    url: crate::GIT_PAGE_URL.to_string(),
                    ..Default::default()
                },
                crate::host::state::GitState {
                    snapshot: crate::state::GitPageSnapshot {
                        workspace: "/repo".to_string(),
                        repository: Some(crate::event::GitRepositorySnapshot::loading(&request)),
                        nonce: 1,
                        diff_viewport: Some(GitDiffViewport {
                            generation: 1,
                            revision: 4,
                            first_line: 0,
                            total_lines: 800,
                            has_more: true,
                            lines: vec![Self::line(DiffKind::Add, 1); 800],
                            markers: Vec::new(),
                            error: String::new(),
                        }),
                        ..Default::default()
                    },
                },
                query,
                PrefetchBudget::fresh(),
                cursor,
                priority,
                GitBranchFilesQuery {
                    repository: PathBuf::from("/repo"),
                    reference: "feature".to_string(),
                    generation: 1,
                    page_revision: 1,
                    catalog,
                    ready: true,
                },
            ))
            .id();
        app.world_mut()
            .get_mut::<GitPageControllerState>(page)
            .unwrap()
            .selected_branch = "feature".to_string();
        let mut reads = Self { app, page };
        if seed_partial_first {
            reads.complete(
                &first_paths,
                0,
                800,
                false,
                true,
                Some(DiffSource::shared_source_lines(Arc::new(vec![
                    Self::line(
                        DiffKind::Add,
                        1
                    );
                    920
                ]))),
            );
        }
        reads
    }

    fn complete(
        &mut self,
        paths: &[Vec<u8>],
        top_line: u32,
        loaded_lines: u32,
        page_complete: bool,
        succeeded: bool,
        document: Option<DiffSource>,
    ) -> bool {
        let page = self.page;
        let mut state =
            bevy::ecs::system::SystemState::<(BranchDiffs, Commands)>::new(self.app.world_mut());
        let (mut diffs, mut commands) = state.get_mut(self.app.world_mut()).unwrap();
        let has_more = diffs.complete(
            page,
            paths,
            top_line,
            loaded_lines,
            page_complete,
            succeeded,
            document,
            &mut commands,
        );
        state.apply(self.app.world_mut());
        has_more
    }

    fn take_next_job(&mut self) -> DiffJob {
        let page = self.page;
        let query = self.app.world().get::<GitDiffQuery>(page).unwrap().clone();
        let mut state =
            bevy::ecs::system::SystemState::<(BranchDiffs, Commands)>::new(self.app.world_mut());
        let (mut diffs, mut commands) = state.get_mut(self.app.world_mut()).unwrap();
        let job = diffs.next_job(page, &query, 0, None, &mut commands);
        state.apply(self.app.world_mut());
        job
    }

    fn seek_job(&mut self, path: &[u8]) -> Option<DiffJob> {
        let page = self.page;
        let query = self.app.world().get::<GitDiffQuery>(page).unwrap().clone();
        let mut state =
            bevy::ecs::system::SystemState::<(BranchDiffs, Commands)>::new(self.app.world_mut());
        let (mut diffs, mut commands) = state.get_mut(self.app.world_mut()).unwrap();
        let job = diffs.seek_job(page, &query, path, 0, &mut commands);
        state.apply(self.app.world_mut());
        job
    }

    fn continuations(&mut self) -> Vec<BranchDiffContinuation> {
        let mut query = self.app.world_mut().query::<&BranchDiffContinuation>();
        let mut items = query.iter(self.app.world()).cloned().collect::<Vec<_>>();
        items.sort_by_key(|item| item.order);
        items
    }

    fn seek(&mut self, generation: u64, revision: u64, path: &str) {
        self.app.world_mut().trigger(UiInput {
            webview: self.page,
            payload: GitDiffSeekRequest {
                generation,
                revision,
                path: path.to_string(),
            },
        });
        self.app.world_mut().flush();
    }

    fn next(&mut self) {
        self.app.world_mut().trigger(UiInput {
            webview: self.page,
            payload: GitDiffNextRequest {
                generation: 1,
                revision: 4,
            },
        });
        self.app.world_mut().flush();
    }

    fn paths(&mut self) -> Vec<Vec<u8>> {
        let mut query = self.app.world_mut().query::<&DiffJob>();
        let mut paths = Vec::new();
        for job in query.iter(self.app.world()) {
            paths.extend(job.branch_paths.clone());
        }
        paths
    }
}
