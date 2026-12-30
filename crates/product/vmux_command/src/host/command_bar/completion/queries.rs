use crate::host::snapshot::{
    CommandBarProjectRoots, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};
use vmux_api::command_bar::{
    CommandBarUiState, PathCompleteRequest, PathCompleteResponse, PathEntry,
};
use vmux_cef::prelude::Browsers;
use vmux_ecs::{JobWake, TaskPoll, UiEvent, UiStateWrite};
use vmux_path::DirectoryEntries;

use super::{
    ActiveCompletionRoot, CompletionIndex, CompletionPhase, CompletionRanker, CompletionRoot,
    CompletionRoots, PendingPathCompletion, PendingProjectCompletion, RecentFilePaths,
    RootWalkBuiltAt, RootWalkOutcome, RootWalkTask,
};

pub(super) struct QueriesPlugin;

impl Plugin for QueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_ecs::UiIpcEventPlugin::<(PathCompleteRequest,)>::default())
            .add_observer(request)
            .add_systems(
                Update,
                (answer_index, ApplyDeferred, start_paths, answer_paths)
                    .chain()
                    .in_set(CompletionPhase::Queries),
            );
    }
}

#[derive(Component)]
struct PathCompletionOperation {
    task: Task<PathCompleteResponse>,
}

fn request(
    trigger: On<UiEvent<PathCompleteRequest>>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    projects: Single<&CommandBarProjectRoots>,
    work: Single<&CommandBarWorkSnapshot>,
    If(browsers): If<NonSend<Browsers>>,
    index: Single<&CompletionIndex>,
    roots: Query<(&CompletionRoot, Option<&RootWalkOutcome>, Has<RootWalkTask>)>,
    mut commands: Commands,
) {
    let asking = trigger.event().page;
    if !browsers.can_emit_to(&asking) {
        return;
    }
    let query = &trigger.event().payload.query;
    let request_id = trigger.event().payload.request_id;
    let wake_job = |world: &mut World| {
        if let Some(wake) = world.get_resource::<JobWake>() {
            wake.0.wake_by_ref();
        }
    };
    let all_roots = Vec::<PathBuf>::from(CompletionRoots(*workspace, *projects));
    let roots_for_query = if query.trim().starts_with(['/', '~', '.']) {
        Vec::new()
    } else {
        all_roots.clone()
    };
    if roots_for_query.is_empty() {
        commands
            .entity(asking)
            .remove::<PendingProjectCompletion>()
            .insert(PendingPathCompletion {
                request_id,
                query: query.to_string(),
            });
        commands.queue(wake_job);
        return;
    }

    let mut walking_any = false;
    let mut ready: Vec<(&Path, &RootWalkOutcome)> = Vec::new();
    for root in &all_roots {
        if let Some((existing, result, walking)) =
            roots.iter().find(|(candidate, _, _)| &candidate.0 == root)
        {
            if roots_for_query.contains(root) {
                walking_any |= walking;
                if let Some(result) = result {
                    ready.push((existing.0.as_path(), result));
                }
            }
        } else {
            let root_owned = root.clone();
            commands.queue(move |world: &mut World| {
                if !world
                    .query::<&CompletionRoot>()
                    .iter(world)
                    .any(|e| e.0 == root_owned)
                {
                    let wake_owned = world.get_resource::<JobWake>().cloned();
                    world.spawn((
                        CompletionRoot(root_owned.clone()),
                        RootWalkTask::from((root_owned.as_path(), wake_owned.as_ref())),
                    ));
                }
            });
            walking_any |= roots_for_query.contains(root);
        }
    }

    if walking_any {
        commands.entity(asking).insert(PendingProjectCompletion {
            request_id,
            query: query.to_string(),
            roots: roots_for_query,
            answered_with: index.generation,
        });
        if ready.is_empty() {
            commands
                .entity(asking)
                .remove::<(PendingPathCompletion, PathCompletionOperation)>();
            return;
        }
    } else {
        commands.entity(asking).remove::<PendingProjectCompletion>();
    }
    let active = Option::<PathBuf>::from(ActiveCompletionRoot(*workspace, *projects));
    let recent = Vec::<String>::from(RecentFilePaths(work.recent_files.as_slice()));
    let Some(response) = Option::<PathCompleteResponse>::from(CompletionRanker {
        roots: &ready,
        active: active.as_deref(),
        recent: &recent,
        query,
        request_id,
    }) else {
        commands.entity(asking).insert(PendingPathCompletion {
            request_id,
            query: query.to_string(),
        });
        commands.queue(wake_job);
        return;
    };
    commands
        .entity(asking)
        .remove::<(PendingPathCompletion, PathCompletionOperation)>();
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        asking, &response,
    ));
}

fn answer_index(
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    projects: Single<&CommandBarProjectRoots>,
    work: Single<&CommandBarWorkSnapshot>,
    browsers: Option<NonSend<Browsers>>,
    index: Single<&CompletionIndex>,
    existing_roots: Query<(
        Entity,
        &CompletionRoot,
        Option<&RootWalkOutcome>,
        Option<&RootWalkBuiltAt>,
        Has<RootWalkTask>,
    )>,
    mut pending: Populated<(Entity, &mut PendingProjectCompletion)>,
    mut commands: Commands,
) {
    let all_roots = Vec::<PathBuf>::from(CompletionRoots(*workspace, *projects));
    let active = Option::<PathBuf>::from(ActiveCompletionRoot(*workspace, *projects));
    let recent = Vec::<String>::from(RecentFilePaths(work.recent_files.as_slice()));
    let generation = index.generation;
    for (webview, mut waiting) in &mut pending {
        if !browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(&webview))
        {
            commands
                .entity(webview)
                .remove::<PendingProjectCompletion>()
                .remove::<PendingPathCompletion>()
                .remove::<PathCompletionOperation>();
            continue;
        }
        let trimmed = waiting.query.trim();
        let roots =
            if trimmed.starts_with('/') || trimmed.starts_with('~') || trimmed.starts_with('.') {
                Vec::new()
            } else {
                all_roots.clone()
            };
        if roots.is_empty() {
            commands
                .entity(webview)
                .remove::<PendingProjectCompletion>();
            continue;
        }
        waiting.roots.clone_from(&roots);
        let mut walking_any = false;
        let mut seen_roots = HashSet::new();
        let mut ready: Vec<(&Path, &RootWalkOutcome)> = Vec::new();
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
            Option::<PathCompleteResponse>::from(CompletionRanker {
                roots: &ready,
                active: active.as_deref(),
                recent: &recent,
                query: &waiting.query,
                request_id: waiting.request_id,
            })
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
                commands.entity(webview).insert(PendingPathCompletion {
                    request_id: waiting.request_id,
                    query: waiting.query.clone(),
                });
                commands.queue(|world: &mut World| {
                    if let Some(wake) = world.get_resource::<JobWake>() {
                        wake.0.wake_by_ref();
                    }
                });
            }
            continue;
        };
        commands
            .entity(webview)
            .remove::<PendingPathCompletion>()
            .remove::<PathCompletionOperation>();
        commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
            webview, &response,
        ));
    }
}

fn start_paths(
    requests: Populated<(Entity, &PendingPathCompletion), Changed<PendingPathCompletion>>,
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
                let base = env::current_dir().unwrap_or_else(|_| home.clone());
                if parent.is_empty() {
                    base
                } else {
                    base.join(parent)
                }
            } else {
                home.join(parent)
            };
            let mut results = Vec::new();
            if let Ok(DirectoryEntries(entries)) =
                DirectoryEntries::try_from(resolved_parent.as_path())
            {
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
            .remove::<PendingPathCompletion>()
            .insert(PathCompletionOperation { task });
    }
}

fn answer_paths(
    browsers: Option<NonSend<Browsers>>,
    mut paths: Populated<(Entity, &mut PathCompletionOperation)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (webview, mut pending) in &mut paths {
        let Some(response) = poll.poll(&mut pending.task) else {
            continue;
        };
        if browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(&webview))
        {
            commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
                webview, &response,
            ));
        }
        commands.entity(webview).remove::<PathCompletionOperation>();
    }
}
