use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};
use bevy_cef::prelude::{Browsers, UiEventPlugin, UiInput};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use vmux_api::command_bar::{CommandBarUiState, PathCompleteRequest, PathCompleteResponse};
use vmux_ecs::{JobWake, UiStateWrite};

use super::{
    CompletionIndex, CompletionPhase, CompletionRanker, CompletionRoot, PathCompletionRequest,
    PendingProjectCompletion, RootSnapshotQuery, RootWalkResult, RootWalkTask, Sources,
};

pub(super) struct QueriesPlugin;

impl Plugin for QueriesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiEventPlugin::<(PathCompleteRequest,)>::default())
            .add_observer(request)
            .add_systems(
                Update,
                (answer_index, start_paths, answer_paths)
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
    roots: RootSnapshotQuery<'w, 's>,
}

fn request(
    trigger: On<UiInput<PathCompleteRequest>>,
    sources: Sources,
    surface: CompletionSurface,
    state: RequestIndex,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let asking = trigger.event().webview;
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
        vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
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
        vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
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
    existing_roots: RootSnapshotQuery,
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
                vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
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
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let task = IoTaskPool::get().spawn(async move {
            let result = crate::driver::CommandBarFsIo::list_directory(
                &query,
                request_id,
                CompletionRanker::MAX_RESULTS,
            );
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
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (webview, mut pending) in &mut paths {
        let Poll::Ready(response) = Future::poll(Pin::new(&mut pending.task), &mut context) else {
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
