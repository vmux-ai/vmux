use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemState;
use vmux_ecs::UiEvent;

use crate::event::{
    DiffKind, DiffLine, DiffNextRequest, DiffSeekRequest, GitDiffViewport, StyledSpan,
};
use crate::host::job::{DiffJob, DiffScope, DiffScopeKind};
use crate::host::repository::{BranchFilesCatalog, DiffSource};
use crate::host::state::GitState;
use crate::state::{PageControllerState, RepositoryUiState};

use super::branch_files::GitBranchFilesQuery;
use super::requests::{GitDiffQuery, PrefetchBudget};
use super::{
    BranchDiffCompletion, BranchDiffContinuation, BranchDiffContinuationOf, BranchDiffCursor,
    BranchDiffPriority, DiffPlugin,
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
        let mut cursor = BranchDiffCursor::from(catalog.clone());
        let priority = BranchDiffPriority::default();
        let mut first_paths = Vec::new();
        if seed_partial_first {
            let _ = super::CursorBatchReady::from((&mut cursor, &mut first_paths));
        }
        let mut query = GitDiffQuery::for_test(1);
        query.target.path = PathBuf::new();
        query.target.scope = DiffScope {
            kind: DiffScopeKind::Branch,
            reference: "feature".to_string(),
        };
        query.page_revision = Some(1);
        query.revision = 4;
        let request = crate::event::RepositoryRequest {
            path: "/repo".to_string(),
            label: "repo".to_string(),
            branch: "feature".to_string(),
            ..Default::default()
        };
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::UiStatePlugin::<RepositoryUiState>::default(),
            DiffPlugin,
        ));
        let page = app
            .world_mut()
            .spawn((
                vmux_ecs::PageMetadata {
                    url: crate::DEFAULT_ROUTE_PREFIX.to_string(),
                    ..Default::default()
                },
                GitState {
                    snapshot: crate::state::PageSnapshot {
                        workspace: "/repo".to_string(),
                        repository: Some(crate::event::RepositorySnapshot::from(&request)),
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
                PrefetchBudget::FRESH,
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
            .get_mut::<PageControllerState>(page)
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
        let mut state = SystemState::<(
            Query<&mut BranchDiffCursor>,
            Query<&mut BranchDiffPriority>,
            Query<(Entity, &BranchDiffContinuationOf)>,
            Commands,
        )>::new(self.app.world_mut());
        let (mut cursors, mut priorities, continuations, mut commands) =
            state.get_mut(self.app.world_mut()).unwrap();
        let mut cursor = cursors.get_mut(page).ok();
        let mut priority = priorities.get_mut(page).ok();
        let has_more = BranchDiffCompletion::from((
            page,
            cursor.as_deref_mut(),
            priority.as_deref_mut(),
            &continuations,
            paths,
            (top_line, loaded_lines, page_complete, succeeded),
            document,
            &mut commands,
        ))
        .0;
        state.apply(self.app.world_mut());
        has_more
    }

    fn take_next_job(&mut self) -> DiffJob {
        let page = self.page;
        let query = self.app.world().get::<GitDiffQuery>(page).unwrap().clone();
        let mut state = SystemState::<(
            Query<&mut BranchDiffCursor>,
            Query<&mut BranchDiffPriority>,
            Query<(Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
            Commands,
        )>::new(self.app.world_mut());
        let (mut cursors, mut priorities, continuations, mut commands) =
            state.get_mut(self.app.world_mut()).unwrap();
        let mut cursor = cursors.get_mut(page).ok();
        let mut priority = priorities.get_mut(page).ok();
        let job = DiffJob::from((
            page,
            &query,
            cursor.as_deref_mut(),
            priority.as_deref_mut(),
            &continuations,
            0,
            None,
            &mut commands,
        ));
        state.apply(self.app.world_mut());
        job
    }

    fn seek_job(&mut self, path: &[u8]) -> Option<DiffJob> {
        let page = self.page;
        let query = self.app.world().get::<GitDiffQuery>(page).unwrap().clone();
        let mut state = SystemState::<(
            Query<&mut BranchDiffCursor>,
            Query<&mut BranchDiffPriority>,
            Query<(Entity, &BranchDiffContinuationOf, &BranchDiffContinuation)>,
            Commands,
        )>::new(self.app.world_mut());
        let (mut cursors, mut priorities, continuations, mut commands) =
            state.get_mut(self.app.world_mut()).unwrap();
        let Ok(mut cursor) = cursors.get_mut(page) else {
            return None;
        };
        let Ok(mut priority) = priorities.get_mut(page) else {
            return None;
        };
        let job = DiffJob::try_from((
            page,
            &query,
            &mut *cursor,
            &mut *priority,
            &continuations,
            path,
            0,
            &mut commands,
        ))
        .ok();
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
        self.app.world_mut().trigger(UiEvent {
            page: self.page,
            payload: DiffSeekRequest {
                generation,
                revision,
                path: path.to_string(),
            },
        });
        self.app.world_mut().flush();
    }

    fn next(&mut self) {
        self.app.world_mut().trigger(UiEvent {
            page: self.page,
            payload: DiffNextRequest {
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
