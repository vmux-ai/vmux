use std::cell::RefCell;
use std::collections::HashSet;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_contract::event::{
    ExplorerSearchCancelRequest, ExplorerSearchCompleted, ExplorerSearchFile, ExplorerSearchMatch,
    ExplorerSearchRunRequest,
};
use vmux_ecs::{
    JobWake, OperationBundle, OperationCompleted, OperationState, OperationTarget, TaskPoll,
    UiEvent, UiIpcEventPlugin, UiPageReady, UiStateWrite,
};
use vmux_project::search::{
    ContentSearch, ContentSearchConfig, ContentSearchFile, ContentSearchStream,
};

use crate::FileView;
use crate::edit::search::TranslatedPattern;
use crate::encoding::DecodedText;
use crate::event::{ExplorerSearchLoadMoreRequest, ExplorerSearchPaginationUiState};
use crate::host::directory::DirectoryPath;
use crate::platform::BoundedRegularFile;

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
            .add_observer(spawn_page)
            .add_observer(finish_project)
            .add_systems(Update, (poll_project, ApplyDeferred).chain());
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

impl From<&SearchPagedState> for ExplorerSearchPaginationUiState {
    fn from(state: &SearchPagedState) -> Self {
        Self {
            generation: state.generation,
            page_count: state.pages.len() as u32,
            has_more: state.has_more,
            loading_more: state.loading_more,
        }
    }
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

#[derive(EntityEvent)]
struct SearchPageOutput {
    #[event_target]
    operation: Entity,
    root: PathBuf,
    files: Vec<ExplorerSearchFile>,
    scanned_paths: HashSet<PathBuf>,
    has_more: bool,
}

impl
    From<(
        Entity,
        ContentSearch,
        Arc<AtomicBool>,
        Arc<AtomicBool>,
        HashSet<PathBuf>,
        usize,
    )> for SearchPageOutput
{
    fn from(
        (operation, scanner, external_cancel, walk_cancel, mut scanned_paths, page_matches): (
            Entity,
            ContentSearch,
            Arc<AtomicBool>,
            Arc<AtomicBool>,
            HashSet<PathBuf>,
            usize,
        ),
    ) -> Self {
        let newly_visited = RefCell::new(Vec::new());
        let (mut files, mut collected, mut has_more) = (Vec::new(), 0usize, false);
        let root = scanner.root.clone();
        let _ = ContentSearchStream::from((
            &scanner,
            walk_cancel.as_ref(),
            |path: &Path| {
                if external_cancel.load(Ordering::Relaxed)
                    || walk_cancel.load(Ordering::Relaxed)
                    || scanned_paths.contains(path)
                {
                    return None;
                }
                let text = BoundedRegularFile::try_from((path, 10 * 1024 * 1024))
                    .ok()
                    .and_then(|file| file.0)
                    .and_then(|bytes| DecodedText::try_from(bytes.as_slice()).ok())
                    .map(|d| d.text);
                newly_visited.borrow_mut().push(path.to_path_buf());
                text
            },
            |file: ContentSearchFile| {
                if collected >= page_matches && !files.is_empty() {
                    has_more = true;
                    newly_visited.borrow_mut().pop_if(|path| path == &file.path);
                    walk_cancel.store(true, Ordering::Relaxed);
                    return;
                }
                collected = collected.saturating_add(file.matches.len());
                files.push(ExplorerSearchFile {
                    path: file.path.to_string_lossy().into_owned(),
                    matches: file
                        .matches
                        .into_iter()
                        .map(|h| ExplorerSearchMatch {
                            line: h.line,
                            col: h.col,
                            end_col: h.end_col,
                            preview: h.preview,
                        })
                        .collect(),
                    capped: file.capped,
                });
            },
        ));
        scanned_paths.extend(newly_visited.into_inner());
        Self {
            operation,
            root,
            files,
            scanned_paths,
            has_more,
        }
    }
}

#[derive(Clone, Copy)]
struct CompiledSearch;

impl From<(&SearchQueryKey, usize, &mut Option<ContentSearch>)> for CompiledSearch {
    fn from((key, limit, out): (&SearchQueryKey, usize, &mut Option<ContentSearch>)) -> Self {
        let translated = key
            .regex
            .then(|| TranslatedPattern::from(key.query.as_str()).0);
        let config = ContentSearchConfig {
            regex: key.regex,
            case_sensitive: key.case_sensitive,
            whole_word: key.whole_word,
            max_matches: usize::MAX,
            max_matches_per_file: limit,
            max_files_scanned: usize::MAX,
            ..ContentSearchConfig::default()
        };
        let pattern = translated.as_deref().unwrap_or(&key.query);
        *out = ContentSearch::try_from((key.root.clone(), pattern, config)).ok();
        Self
    }
}

#[derive(EntityEvent)]
struct SpawnSearchPage {
    #[event_target]
    view: Entity,
    generation: u64,
    key: SearchQueryKey,
    scanner: Option<ContentSearch>,
    already_scanned: HashSet<PathBuf>,
}

fn spawn_page(
    mut trigger: On<SpawnSearchPage>,
    policies: Query<&SearchPagePolicy>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let event = trigger.event_mut();
    let Some(scanner) = event.scanner.take() else {
        return;
    };
    let (view, generation, key) = (event.view, event.generation, event.key.clone());
    let already_scanned = mem::take(&mut event.already_scanned);
    let external_cancel = Arc::new(AtomicBool::new(false));
    let walk_cancel = Arc::new(AtomicBool::new(false));
    let (worker_external, worker_walk) = (external_cancel.clone(), walk_cancel.clone());
    let page_matches = policies
        .iter()
        .next()
        .map_or(DEFAULT_PAGE_MATCHES, |p| p.page_matches)
        .max(1);
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let operation = commands.spawn_empty().id();
    let task = IoTaskPool::get().spawn(async move {
        let output = SearchPageOutput::from((
            operation,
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
    commands.entity(operation).insert((
        OperationBundle::named("editor.search").running(),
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

fn reemit_pagination(
    trigger: On<UiPageReady>,
    paged: Query<&SearchPagedState>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if let Ok(state) = paged.get(entity) {
        commands.trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
            entity,
            &ExplorerSearchPaginationUiState::from(state),
        ));
    }
}

fn cancel_project(
    trigger: On<ExplorerSearchCancelRequest>,
    runs: Query<(Entity, &SearchRun, &OperationState)>,
    mut commands: Commands,
) {
    for (operation, run, state) in &runs {
        if run.view != trigger.entity {
            continue;
        }
        run.external_cancel.store(true, Ordering::Relaxed);
        run.walk_cancel.store(true, Ordering::Relaxed);
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search canceled".to_string()),
            });
        }
        commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
    }
    commands.entity(trigger.entity).remove::<SearchPagedState>();
    commands.trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
        trigger.entity,
        &ExplorerSearchPaginationUiState::default(),
    ));
}

fn start_project(
    trigger: On<ExplorerSearchRunRequest>,
    views: Query<&FileView>,
    runs: Query<(Entity, &SearchRun, &OperationState)>,
    policies: Query<&SearchPagePolicy>,
    mut commands: Commands,
) {
    let view = trigger.entity;
    for (operation, run, state) in &runs {
        if run.view != view {
            continue;
        }
        run.external_cancel.store(true, Ordering::Relaxed);
        run.walk_cancel.store(true, Ordering::Relaxed);
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search superseded".to_string()),
            });
        }
        commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
    }
    let Ok(file) = views.get(view) else {
        return;
    };
    let key = SearchQueryKey {
        root: PathBuf::from(DirectoryPath(&file.path)),
        query: trigger.query.clone(),
        regex: trigger.regex,
        case_sensitive: trigger.case_sensitive,
        whole_word: trigger.whole_word,
    };
    let policy = policies.iter().next().copied().unwrap_or_default();
    let mut scanner = None;
    let _ = CompiledSearch::from((&key, policy.max_matches_per_file, &mut scanner));
    let Some(scanner) = scanner else {
        commands.entity(view).remove::<SearchPagedState>();
        commands.trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
            view,
            &ExplorerSearchPaginationUiState::default(),
        ));
        return;
    };
    let state = SearchPagedState {
        key: key.clone(),
        generation: trigger.generation,
        pages: Vec::new(),
        seen_paths: HashSet::new(),
        scanned_paths: HashSet::new(),
        has_more: false,
        loading_more: true,
    };
    commands.trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
        view,
        &ExplorerSearchPaginationUiState::from(&state),
    ));
    commands.entity(view).insert(state);
    commands.trigger(SpawnSearchPage {
        view,
        generation: trigger.generation,
        key,
        scanner: Some(scanner),
        already_scanned: HashSet::new(),
    });
}

fn load_more_project(
    trigger: On<UiEvent<ExplorerSearchLoadMoreRequest>>,
    mut paged: Query<&mut SearchPagedState>,
    runs: Query<&SearchRun>,
    policies: Query<&SearchPagePolicy>,
    mut commands: Commands,
) {
    let view = trigger.event().page;
    let Ok(mut state) = paged.get_mut(view) else {
        return;
    };
    let policy = policies.iter().next().copied().unwrap_or_default();
    if !state.has_more
        || state.loading_more
        || state.pages.len() >= policy.max_pages
        || runs.iter().any(|run| run.view == view)
    {
        return;
    }
    let mut scanner = None;
    let _ = CompiledSearch::from((&state.key, policy.max_matches_per_file, &mut scanner));
    let Some(scanner) = scanner else {
        state.has_more = false;
        commands.trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
            view,
            &ExplorerSearchPaginationUiState::from(&*state),
        ));
        return;
    };
    state.loading_more = true;
    commands.trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
        view,
        &ExplorerSearchPaginationUiState::from(&*state),
    ));
    commands.trigger(SpawnSearchPage {
        view,
        generation: state.generation,
        key: state.key.clone(),
        scanner: Some(scanner),
        already_scanned: state.scanned_paths.clone(),
    });
}

fn poll_project(
    mut tasks: Populated<(Entity, &mut SearchTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (operation, mut task) in &mut tasks {
        if let Some(output) = TaskPoll(wake.as_deref()).poll(&mut task.0) {
            commands.entity(operation).remove::<SearchTask>();
            commands.trigger(output);
        }
    }
}

fn finish_project(
    mut trigger: On<SearchPageOutput>,
    runs: Query<(&SearchRun, &OperationState)>,
    mut paged: Query<&mut SearchPagedState>,
    policies: Query<&SearchPagePolicy>,
    mut commands: Commands,
) {
    let operation = trigger.event_target();
    let Ok((run, state)) = runs.get(operation) else {
        return;
    };
    commands.entity(operation).remove::<SearchRun>();
    let active = matches!(state, OperationState::Pending | OperationState::Running);
    if run.external_cancel.load(Ordering::Relaxed) || !active {
        if active {
            commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search canceled".into()),
            });
        }
        return;
    }
    let Ok(mut paged_state) = paged.get_mut(run.view) else {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Err("Search state retired".into()),
        });
        return;
    };
    if paged_state.generation != run.generation || paged_state.key != run.key {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Err("Search generation stale".into()),
        });
        return;
    }
    let max_pages = policies
        .iter()
        .next()
        .map_or(DEFAULT_MAX_PAGES, |p| p.max_pages);
    let output = trigger.event_mut();
    let page_files = mem::take(&mut output.files)
        .into_iter()
        .filter(|file| paged_state.seen_paths.insert(PathBuf::from(&file.path)))
        .collect();
    paged_state.pages.push(page_files);
    paged_state.scanned_paths = mem::take(&mut output.scanned_paths);
    paged_state.has_more = output.has_more && paged_state.pages.len() < max_pages;
    paged_state.loading_more = false;
    let combined_files: Vec<_> = paged_state.pages.iter().flatten().cloned().collect();
    commands.trigger(OperationCompleted {
        entity: operation,
        result: Ok(()),
    });
    commands.trigger(UiStateWrite::<ExplorerSearchPaginationUiState>::from_event(
        run.view,
        &ExplorerSearchPaginationUiState::from(&*paged_state),
    ));
    commands.trigger(ExplorerSearchCompleted {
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

#[cfg(test)]
mod tests;
