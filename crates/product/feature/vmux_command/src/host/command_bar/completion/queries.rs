use bevy_app::prelude::*;
use bevy_cef::prelude::Browsers;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task};
use std::path::{Path, PathBuf};
use vmux_api::command_bar::{
    CommandBarUiState, PathCompleteRequest, PathCompleteResponse, PathEntry,
};
use vmux_ecs::{JobWake, TaskPoll, UiStateWrite};

use super::{
    CompletionIndex, CompletionPhase, CompletionRanker, CompletionRoot, PathCompletionRequest,
    PendingProjectCompletion, RootWalkBuiltAt, RootWalkResult, RootWalkTask, Sources,
};

pub(super) struct QueriesPlugin;

impl Plugin for QueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_ecs::UiIpcEventPlugin::<(PathCompleteRequest,)>::default())
            .add_observer(request)
            .add_systems(
                Update,
                (
                    answer_index,
                    start_paths.run_if(any_with_component::<PathCompletionRequest>),
                    answer_paths,
                )
                    .chain()
                    .in_set(CompletionPhase::Queries),
            );
    }
}

#[derive(Component)]
struct PathCompletionOperation {
    task: Task<PathCompleteResponse>,
}

#[derive(SystemParam)]
struct CompletionSurface<'w, 's> {
    browsers: Option<NonSend<'w, Browsers>>,
    index: Single<'w, 's, &'static CompletionIndex>,
}

impl CompletionSurface<'_, '_> {
    fn can_emit_to(&self, entity: &Entity) -> bool {
        self.browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(entity))
    }

    fn generation(&self) -> u64 {
        self.index.generation
    }
}

#[derive(SystemParam)]
struct RequestIndex<'w, 's> {
    pending: Query<'w, 's, &'static PendingProjectCompletion>,
    roots: Query<
        'w,
        's,
        (
            Entity,
            &'static CompletionRoot,
            Option<&'static RootWalkResult>,
            Option<&'static RootWalkBuiltAt>,
            Has<RootWalkTask>,
        ),
    >,
}

fn request(
    trigger: On<vmux_ecs::UiEvent<PathCompleteRequest>>,
    sources: Sources,
    surface: CompletionSurface,
    state: RequestIndex,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let asking = trigger.event().page;
    if !surface.can_emit_to(&asking) {
        return;
    }
    let query = &trigger.event().payload.query;
    let request_id = trigger.event().payload.request_id;
    let roots = sources.roots(query);
    if roots.is_empty() {
        commands
            .entity(asking)
            .remove::<PendingProjectCompletion>()
            .insert(PathCompletionRequest {
                request_id,
                query: query.to_string(),
            });
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
        return;
    }
    let mut wanted = sources.all();
    for waiting in &state.pending {
        Sources::include(&mut wanted, &waiting.roots);
    }
    Sources::include(&mut wanted, &roots);

    let mut walking_any = false;
    let mut ready: Vec<(&Path, &RootWalkResult)> = Vec::new();
    for root in &wanted {
        if let Some((_, existing, result, _, walking)) = state
            .roots
            .iter()
            .find(|(_, candidate, _, _, _)| &candidate.0 == root)
        {
            if roots.contains(root) {
                walking_any |= walking;
                if let Some(result) = result {
                    ready.push((existing.0.as_path(), result));
                }
            }
        } else {
            let root_owned = root.clone();
            let wake_owned = wake.as_deref().cloned();
            commands.queue(move |world: &mut World| {
                let exists = world
                    .query::<&CompletionRoot>()
                    .iter(world)
                    .any(|existing| existing.0 == root_owned);
                if !exists {
                    world.spawn((
                        CompletionRoot(root_owned.clone()),
                        RootWalkTask::spawn(&root_owned, wake_owned.as_ref()),
                    ));
                }
            });
            if roots.contains(root) {
                walking_any = true;
            }
        }
    }

    if walking_any {
        commands.entity(asking).insert(PendingProjectCompletion {
            request_id,
            query: query.to_string(),
            roots: roots.clone(),
            answered_with: surface.generation(),
        });
        if ready.is_empty() {
            commands
                .entity(asking)
                .remove::<PathCompletionRequest>()
                .remove::<PathCompletionOperation>();
            return;
        }
    } else {
        commands.entity(asking).remove::<PendingProjectCompletion>();
    }
    let active = sources.active_root();
    let recent = sources.recent_paths();
    let Some(response) =
        CompletionRanker(&ready).rank(active.as_deref(), &recent, query, request_id)
    else {
        commands.entity(asking).insert(PathCompletionRequest {
            request_id,
            query: query.to_string(),
        });
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
        return;
    };
    commands
        .entity(asking)
        .remove::<PathCompletionRequest>()
        .remove::<PathCompletionOperation>();
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        asking, &response,
    ));
}

fn answer_index(
    sources: Sources,
    surface: CompletionSurface,
    existing_roots: Query<(
        Entity,
        &CompletionRoot,
        Option<&RootWalkResult>,
        Option<&RootWalkBuiltAt>,
        Has<RootWalkTask>,
    )>,
    mut pending: Query<(Entity, &mut PendingProjectCompletion)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    if pending.is_empty() {
        return;
    }
    let active = sources.active_root();
    let recent = sources.recent_paths();
    let generation = surface.generation();
    for (webview, mut waiting) in &mut pending {
        if !surface.can_emit_to(&webview) {
            commands
                .entity(webview)
                .remove::<PendingProjectCompletion>()
                .remove::<PathCompletionRequest>()
                .remove::<PathCompletionOperation>();
            continue;
        }
        let roots = sources.roots(&waiting.query);
        if roots.is_empty() {
            commands
                .entity(webview)
                .remove::<PendingProjectCompletion>();
            continue;
        }
        waiting.roots.clone_from(&roots);
        let mut walking_any = false;
        let mut seen_roots = std::collections::HashSet::new();
        let mut ready: Vec<(&Path, &RootWalkResult)> = Vec::new();
        for (_, root, result, _, walking) in &existing_roots {
            if !roots.contains(&root.0) {
                continue;
            }
            walking_any |= walking;
            if let Some(result) = result
                && seen_roots.insert(root.0.as_path())
            {
                ready.push((root.0.as_path(), result));
            }
        }
        let response = if waiting.answered_with != generation {
            waiting.answered_with = generation;
            CompletionRanker(&ready).rank(
                active.as_deref(),
                &recent,
                &waiting.query,
                waiting.request_id,
            )
        } else {
            None
        };
        if !walking_any {
            commands
                .entity(webview)
                .remove::<PendingProjectCompletion>();
        }
        let Some(response) = response else {
            if !walking_any {
                commands.entity(webview).insert(PathCompletionRequest {
                    request_id: waiting.request_id,
                    query: waiting.query.clone(),
                });
                if let Some(wake) = wake.as_deref() {
                    wake.0.wake_by_ref();
                }
            }
            continue;
        };
        commands
            .entity(webview)
            .remove::<PathCompletionRequest>()
            .remove::<PathCompletionOperation>();
        commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
            webview, &response,
        ));
    }
}

fn start_paths(
    requests: Query<(Entity, &PathCompletionRequest), Changed<PathCompletionRequest>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (webview, request) in &requests {
        let query = request.query.clone();
        let request_id = request.request_id;
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let home = vmux_path::UserHome::current()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"));
            let (parent, prefix) = match query.rfind('/') {
                Some(pos) => query
                    .split_at_checked(pos + 1)
                    .unwrap_or(("", query.as_str())),
                None => ("", query.as_str()),
            };
            let resolved_parent = if let Some(rest) = parent.strip_prefix("~/") {
                home.join(rest)
            } else if parent.starts_with('/') {
                PathBuf::from(parent)
            } else if parent.is_empty() || parent.starts_with("./") || parent.starts_with("../") {
                let base = std::env::current_dir().unwrap_or_else(|_| home.clone());
                if parent.is_empty() {
                    base
                } else {
                    base.join(parent)
                }
            } else {
                home.join(parent)
            };
            let mut results = Vec::new();
            if let Ok(entries) = crate::storage::LocalFs::read_dir(&resolved_parent) {
                let prefix_lower = prefix.to_lowercase();
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
                    if !prefix.is_empty() && !name.to_lowercase().starts_with(&prefix_lower) {
                        continue;
                    }
                    let child = resolved_parent.join(&name);
                    let (display_name, full_path) = if is_dir {
                        (format!("{name}/"), format!("{}/", child.display()))
                    } else {
                        (name, child.display().to_string())
                    };
                    results.push(PathEntry {
                        name: display_name,
                        is_dir,
                        full_path,
                        project: String::new(),
                    });
                }
                results.sort_by(|a, b| {
                    let (a_hidden, b_hidden) = (a.name.starts_with('.'), b.name.starts_with('.'));
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then(a_hidden.cmp(&b_hidden))
                        .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            let total_count = results.len();
            results.truncate(CompletionRanker::MAX_RESULTS);
            let result = PathCompleteResponse {
                request_id,
                truncated: total_count > results.len(),
                total: u32::try_from(total_count).unwrap_or(u32::MAX),
                completions: results,
            };
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        commands
            .entity(webview)
            .remove::<PathCompletionRequest>()
            .insert(PathCompletionOperation { task });
    }
}

fn answer_paths(
    surface: CompletionSurface,
    mut paths: Query<(Entity, &mut PathCompletionOperation)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (webview, mut pending) in &mut paths {
        let Some(response) = poll.poll(&mut pending.task) else {
            continue;
        };
        if surface.can_emit_to(&webview) {
            commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
                webview, &response,
            ));
        }
        commands.entity(webview).remove::<PathCompletionOperation>();
    }
}
