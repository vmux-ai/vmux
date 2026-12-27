use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task};
use vmux_contract::event::{
    ExplorerSearchCancelRequest, ExplorerSearchCompleted, ExplorerSearchFile, ExplorerSearchMatch,
    ExplorerSearchRunRequest,
};
use vmux_ecs::{
    JobWake, OperationBundle, OperationCompleted, OperationState, OperationTarget, TaskPoll,
    UiEvent, UiIpcEventPlugin, UiPageReady, UiStateWrite,
};
use vmux_project::search::{ContentSearch, ContentSearchConfig};

use crate::FileView;
use crate::event::{ExplorerSearchLoadMoreRequest, ExplorerSearchPaginationUiState};

const DEFAULT_PAGE_MATCHES: usize = 200;
const DEFAULT_MAX_PAGES: usize = 50;

pub(crate) struct SearchPlugin;

impl Plugin for SearchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(ExplorerSearchLoadMoreRequest,)>::default())
            .add_observer(start_project)
            .add_observer(load_more_project)
            .add_observer(cancel_project)
            .add_observer(reemit_pagination)
            .add_systems(Update, finish_project);
        let world = app.world_mut();
        if world
            .query::<&SearchPagePolicy>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Search page policy"), SearchPagePolicy::default()));
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SearchPagePolicy {
    pub(crate) page_matches: usize,
    pub(crate) max_matches_per_file: usize,
    pub(crate) max_pages: usize,
}

impl Default for SearchPagePolicy {
    fn default() -> Self {
        Self {
            page_matches: DEFAULT_PAGE_MATCHES,
            max_matches_per_file: ContentSearchConfig::default().max_matches_per_file,
            max_pages: DEFAULT_MAX_PAGES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SearchQueryKey {
    root: PathBuf,
    query: String,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
}

#[derive(Component)]
struct SearchPagedState {
    key: SearchQueryKey,
    generation: u64,
    pages: Vec<Vec<ExplorerSearchFile>>,
    seen_paths: HashSet<PathBuf>,
    scanned_paths: HashSet<PathBuf>,
    has_more: bool,
    loading_more: bool,
}

#[derive(Component)]
struct SearchRun {
    view: Entity,
    generation: u64,
    key: SearchQueryKey,
    external_cancel: Arc<AtomicBool>,
    walk_cancel: Arc<AtomicBool>,
}

#[derive(Component)]
struct SearchTask(Task<SearchPageOutput>);

struct SearchPageOutput {
    root: PathBuf,
    files: Vec<ExplorerSearchFile>,
    scanned_paths: HashSet<PathBuf>,
    has_more: bool,
}

impl
    From<(
        ContentSearch,
        Arc<AtomicBool>,
        Arc<AtomicBool>,
        HashSet<PathBuf>,
        usize,
    )> for SearchPageOutput
{
    fn from(
        (scanner, external_cancel, walk_cancel, already_scanned, page_matches): (
            ContentSearch,
            Arc<AtomicBool>,
            Arc<AtomicBool>,
            HashSet<PathBuf>,
            usize,
        ),
    ) -> Self {
        let newly_visited = RefCell::new(Vec::<PathBuf>::new());
        let (mut files, mut collected, mut has_more) = (Vec::new(), 0usize, false);
        let root = scanner.root().to_path_buf();
        let _ = scanner.stream_with_reader(
            &walk_cancel,
            |path| {
                if external_cancel.load(Ordering::Relaxed)
                    || walk_cancel.load(Ordering::Relaxed)
                    || already_scanned.contains(path)
                {
                    return None;
                }
                let text = crate::encoding::DecodedText::read(path).map(|d| d.text);
                newly_visited.borrow_mut().push(path.to_path_buf());
                text
            },
            |file| {
                if collected >= page_matches && !files.is_empty() {
                    has_more = true;
                    let mut visited = newly_visited.borrow_mut();
                    if visited.last().is_some_and(|path| path == &file.path) {
                        visited.pop();
                    }
                    walk_cancel.store(true, Ordering::Relaxed);
                    return;
                }
                collected = collected.saturating_add(file.matches.len());
                let matches = file
                    .matches
                    .into_iter()
                    .map(|h| ExplorerSearchMatch {
                        line: h.line,
                        col: h.col,
                        end_col: h.end_col,
                        preview: h.preview,
                    })
                    .collect();
                files.push(ExplorerSearchFile {
                    path: file.path.to_string_lossy().into_owned(),
                    matches,
                    capped: file.capped,
                });
            },
        );
        let mut scanned_paths = already_scanned;
        scanned_paths.extend(newly_visited.into_inner());
        Self {
            root,
            files,
            scanned_paths,
            has_more,
        }
    }
}

#[derive(SystemParam)]
struct SearchPageLauncher<'w, 's> {
    policies: Query<'w, 's, &'static SearchPagePolicy>,
    wake: Option<Res<'w, JobWake>>,
    commands: Commands<'w, 's>,
}

impl SearchPageLauncher<'_, '_> {
    fn policy(&self) -> SearchPagePolicy {
        self.policies.iter().next().copied().unwrap_or_default()
    }

    fn compile(&self, key: &SearchQueryKey) -> Option<ContentSearch> {
        let pattern = if key.regex {
            crate::edit::search::Search::translate(&key.query)
        } else {
            key.query.clone()
        };
        let config = ContentSearchConfig {
            regex: key.regex,
            case_sensitive: key.case_sensitive,
            whole_word: key.whole_word,
            max_matches: usize::MAX,
            max_matches_per_file: self.policy().max_matches_per_file,
            max_files_scanned: usize::MAX,
            ..ContentSearchConfig::default()
        };
        ContentSearch::compile(key.root.clone(), &pattern, config).ok()
    }

    fn publish(&mut self, entity: Entity, state: ExplorerSearchPaginationUiState) {
        self.commands
            .trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
                entity, &state,
            ));
    }

    fn spawn_page(
        &mut self,
        view: Entity,
        generation: u64,
        key: SearchQueryKey,
        scanner: ContentSearch,
        already_scanned: HashSet<PathBuf>,
    ) {
        let external_cancel = Arc::new(AtomicBool::new(false));
        let walk_cancel = Arc::new(AtomicBool::new(false));
        let (worker_external, worker_walk) = (external_cancel.clone(), walk_cancel.clone());
        let page_matches = self.policy().page_matches.max(1);
        let wake = self.wake.as_deref().map(|wake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let output = SearchPageOutput::from((
                scanner,
                worker_external,
                worker_walk,
                already_scanned,
                page_matches,
            ));
            if let Some(wake) = wake {
                wake.wake();
            }
            output
        });
        self.commands.spawn((
            OperationBundle::try_new("editor.search").unwrap().running(),
            OperationTarget::new(view),
            ChildOf(view),
            SearchRun {
                view,
                generation,
                key,
                external_cancel,
                walk_cancel,
            },
            SearchTask(task),
        ));
    }
}

fn reemit_pagination(
    trigger: On<UiPageReady>,
    paged: Query<&SearchPagedState>,
    mut launcher: SearchPageLauncher,
) {
    let entity = trigger.event().page;
    let Ok(state) = paged.get(entity) else {
        return;
    };
    launcher.publish(
        entity,
        ExplorerSearchPaginationUiState {
            generation: state.generation,
            page_count: state.pages.len() as u32,
            has_more: state.has_more,
            loading_more: state.loading_more,
        },
    );
}

fn cancel_project(
    trigger: On<ExplorerSearchCancelRequest>,
    runs: Query<(Entity, &SearchRun, &OperationState)>,
    mut launcher: SearchPageLauncher,
) {
    for (operation, run, state) in &runs {
        if run.view != trigger.entity {
            continue;
        }
        run.external_cancel.store(true, Ordering::Relaxed);
        run.walk_cancel.store(true, Ordering::Relaxed);
        if matches!(state, OperationState::Pending | OperationState::Running) {
            launcher.commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search canceled".to_string()),
            });
        }
        launcher
            .commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
    }
    launcher
        .commands
        .entity(trigger.entity)
        .remove::<SearchPagedState>();
    launcher.publish(trigger.entity, ExplorerSearchPaginationUiState::default());
}

fn start_project(
    trigger: On<ExplorerSearchRunRequest>,
    views: Query<&FileView>,
    runs: Query<(Entity, &SearchRun, &OperationState)>,
    mut launcher: SearchPageLauncher,
) {
    let view = trigger.entity;
    for (operation, run, state) in &runs {
        if run.view != view {
            continue;
        }
        run.external_cancel.store(true, Ordering::Relaxed);
        run.walk_cancel.store(true, Ordering::Relaxed);
        if matches!(state, OperationState::Pending | OperationState::Running) {
            launcher.commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search superseded".to_string()),
            });
        }
        launcher
            .commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
    }
    let Ok(file) = views.get(view) else {
        return;
    };
    let root = crate::host::directory::DirectoryPath(&file.path).project_root();
    let key = SearchQueryKey {
        root,
        query: trigger.query.clone(),
        regex: trigger.regex,
        case_sensitive: trigger.case_sensitive,
        whole_word: trigger.whole_word,
    };
    let Some(scanner) = launcher.compile(&key) else {
        launcher.commands.entity(view).remove::<SearchPagedState>();
        launcher.publish(view, ExplorerSearchPaginationUiState::default());
        return;
    };
    launcher.commands.entity(view).insert(SearchPagedState {
        key: key.clone(),
        generation: trigger.generation,
        pages: Vec::new(),
        seen_paths: HashSet::new(),
        scanned_paths: HashSet::new(),
        has_more: false,
        loading_more: true,
    });
    launcher.publish(
        view,
        ExplorerSearchPaginationUiState {
            generation: trigger.generation,
            page_count: 0,
            has_more: false,
            loading_more: true,
        },
    );
    launcher.spawn_page(view, trigger.generation, key, scanner, HashSet::new());
}

fn load_more_project(
    trigger: On<UiEvent<ExplorerSearchLoadMoreRequest>>,
    mut paged: Query<&mut SearchPagedState>,
    runs: Query<&SearchRun>,
    mut launcher: SearchPageLauncher,
) {
    let view = trigger.event().page;
    let Ok(mut state) = paged.get_mut(view) else {
        return;
    };
    if !state.has_more || state.loading_more || state.pages.len() >= launcher.policy().max_pages {
        return;
    }
    if runs.iter().any(|run| run.view == view) {
        return;
    }
    let Some(scanner) = launcher.compile(&state.key) else {
        state.has_more = false;
        launcher.publish(
            view,
            ExplorerSearchPaginationUiState {
                generation: state.generation,
                page_count: state.pages.len() as u32,
                has_more: false,
                loading_more: false,
            },
        );
        return;
    };
    state.loading_more = true;
    launcher.publish(
        view,
        ExplorerSearchPaginationUiState {
            generation: state.generation,
            page_count: state.pages.len() as u32,
            has_more: true,
            loading_more: true,
        },
    );
    launcher.spawn_page(
        view,
        state.generation,
        state.key.clone(),
        scanner,
        state.scanned_paths.clone(),
    );
}

fn finish_project(
    mut tasks: Populated<(Entity, &SearchRun, &mut SearchTask, &OperationState)>,
    mut paged: Query<&mut SearchPagedState>,
    mut launcher: SearchPageLauncher,
) {
    for (operation, run, mut task, state) in &mut tasks {
        let Some(output) = TaskPoll(launcher.wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        launcher
            .commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
        let canceled = run.external_cancel.load(Ordering::Relaxed)
            || !matches!(state, OperationState::Pending | OperationState::Running);
        if canceled {
            if matches!(state, OperationState::Pending | OperationState::Running) {
                launcher.commands.trigger(OperationCompleted {
                    entity: operation,
                    result: Err("Search canceled".to_string()),
                });
            }
            continue;
        }
        let Ok(mut paged_state) = paged.get_mut(run.view) else {
            launcher.commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search state retired".to_string()),
            });
            continue;
        };
        if paged_state.generation != run.generation || paged_state.key != run.key {
            launcher.commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search generation stale".to_string()),
            });
            continue;
        }
        let mut page_files = Vec::with_capacity(output.files.len());
        for file in output.files {
            if paged_state.seen_paths.insert(PathBuf::from(&file.path)) {
                page_files.push(file);
            }
        }
        paged_state.pages.push(page_files);
        paged_state.scanned_paths = output.scanned_paths;
        paged_state.has_more =
            output.has_more && paged_state.pages.len() < launcher.policy().max_pages;
        paged_state.loading_more = false;
        let mut combined_files = Vec::new();
        for page in &paged_state.pages {
            combined_files.extend(page.iter().cloned());
        }
        launcher.commands.trigger(OperationCompleted {
            entity: operation,
            result: Ok(()),
        });
        launcher.publish(
            run.view,
            ExplorerSearchPaginationUiState {
                generation: paged_state.generation,
                page_count: paged_state.pages.len() as u32,
                has_more: paged_state.has_more,
                loading_more: false,
            },
        );
        launcher.commands.trigger(ExplorerSearchCompleted {
            entity: run.view,
            generation: run.generation,
            root: output.root.to_string_lossy().into_owned(),
            query: run.key.query.clone(),
            regex: run.key.regex,
            case_sensitive: run.key.case_sensitive,
            whole_word: run.key.whole_word,
            files: combined_files,
            capped: paged_state.has_more,
        });
    }
}

#[cfg(test)]
mod tests;
