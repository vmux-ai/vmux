use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, TaskPoolBuilder};
use dioxus::prelude::*;
use vmux_app::ecs::{AsyncTask, TaskOutcome, TaskPlugin, TaskToken, TaskWake, TaskWaker};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves entity-owned async work on Bevy's IoTaskPool with race-free TaskToken cancellation
// that automatically discards stale results.
fn main() {
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    let mut config = DesktopConfig {
        title: ("ECS Primitive: TaskPlugin").into(),
        width: 720,
        height: 520,
        startup_page: Some(&TASK_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            TaskPlugin::<String>::default(),
            AsyncTaskExamplePlugin,
        ))
        .run();
}

static TASK_PAGE: Page = Page {
    url: "app://primitive-async-task/",
    component: AsyncTaskView,
    title: "Async Task",
    permissions: &[
        AsyncTaskUiState::PERMISSION,
        SpawnTaskEvent::PERMISSION,
        CancelTaskEvent::PERMISSION,
        ClearFinishedEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct AsyncTaskExamplePlugin;

impl Plugin for AsyncTaskExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            AsyncTaskUiState,
            (SpawnTaskEvent, CancelTaskEvent, ClearFinishedEvent),
        >::default())
            .insert_resource(NextTaskId(1))
            .add_systems(Startup, seed_tasks)
            .add_observer(on_spawn_task)
            .add_observer(on_cancel_task)
            .add_observer(on_clear_finished)
            .add_systems(Update, (collect_results, publish_state).chain());
    }
}

#[component]
fn AsyncTaskView() -> Element {
    let binding = use_ui_state::<AsyncTaskUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "TaskPlugin<String>" }
                p { class: "text-xs text-zinc-400",
                    "Spawns entity-owned AsyncTask<String> futures on IoTaskPool. Canceling via TaskToken discards the result before it can apply."
                }
            }
            div { class: "flex flex-wrap gap-2",
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SpawnTaskEvent { delay_ms: 300 });
                    },
                    "+ Fast Task (300ms)"
                }
                button {
                    class: "rounded-lg bg-amber-600 hover:bg-amber-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SpawnTaskEvent { delay_ms: 2500 });
                    },
                    "+ Slow Task (2.5s)"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ClearFinishedEvent {});
                    },
                    "Clear Finished"
                }
            }
            div { class: "space-y-2",
                if state.tasks.is_empty() {
                    div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 text-sm text-zinc-400",
                        "No tasks spawned yet."
                    }
                }
                for task in state.tasks {
                    TaskRowCard { task }
                }
            }
        }
    }
}

#[component]
fn TaskRowCard(task: TaskRow) -> Element {
    let badge_class = match task.status.as_str() {
        "Running" => {
            "rounded-full bg-blue-600/25 border border-blue-500/40 px-2.5 py-0.5 text-xs font-medium text-blue-300"
        }
        "Completed" => {
            "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs font-medium text-emerald-300"
        }
        _ => {
            "rounded-full bg-red-600/25 border border-red-500/40 px-2.5 py-0.5 text-xs font-medium text-red-300"
        }
    };
    let can_cancel = task.status == "Running";
    let id = task.id;
    rsx! {
        div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-4 py-3",
            div { class: "space-y-0.5",
                div { class: "flex items-center gap-2",
                    span { class: "text-sm font-mono text-zinc-100", "Task #{task.id}" }
                    span { class: "text-xs text-zinc-500", "({task.delay_ms}ms)" }
                    span { class: badge_class, "{task.status}" }
                }
                if !task.output.is_empty() {
                    div { class: "text-xs font-mono text-zinc-400", "{task.output}" }
                }
            }
            if can_cancel {
                button {
                    class: "rounded-lg border border-red-700/60 bg-red-950/60 hover:bg-red-900/70 px-3 py-1 text-xs font-medium text-red-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&CancelTaskEvent { id });
                    },
                    "Cancel Token"
                }
            }
        }
    }
}

fn spawn_tracked_task(
    commands: &mut Commands,
    next_id: &mut NextTaskId,
    wake: Option<&TaskWake>,
    delay_ms: u64,
) -> Entity {
    let id = next_id.0;
    next_id.0 += 1;
    let task = AsyncTask::new(IoTaskPool::get().spawn(async move {
        std::thread::sleep(Duration::from_millis(delay_ms));
        format!("computed payload #{id}")
    }));
    let mut entity = commands.spawn((
        TrackedTask {
            id,
            delay_ms,
            outcome: None,
        },
        task,
    ));
    if let Some(wake) = wake {
        entity.insert(TaskWaker::new(wake.0.clone()));
    }
    entity.id()
}

fn seed_tasks(
    mut next_id: ResMut<NextTaskId>,
    wake: Option<Res<TaskWake>>,
    mut commands: Commands,
) {
    spawn_tracked_task(&mut commands, &mut next_id, wake.as_deref(), 250);
    spawn_tracked_task(&mut commands, &mut next_id, wake.as_deref(), 2500);
}

fn on_spawn_task(
    trigger: On<UiEvent<SpawnTaskEvent>>,
    mut next_id: ResMut<NextTaskId>,
    wake: Option<Res<TaskWake>>,
    mut commands: Commands,
) {
    spawn_tracked_task(
        &mut commands,
        &mut next_id,
        wake.as_deref(),
        trigger.event().delay_ms,
    );
}

fn on_cancel_task(trigger: On<UiEvent<CancelTaskEvent>>, tasks: Query<(&TrackedTask, &TaskToken)>) {
    let wanted = trigger.event().id;
    if let Some((_, token)) = tasks.iter().find(|(task, _)| task.id == wanted) {
        token.cancel();
    }
}

fn on_clear_finished(
    _trigger: On<UiEvent<ClearFinishedEvent>>,
    tasks: Query<(Entity, &TrackedTask, &TaskToken), Without<AsyncTask<String>>>,
    mut commands: Commands,
) {
    for (entity, task, token) in &tasks {
        if task.outcome.is_some() || bool::from(&token) {
            commands.entity(entity).despawn();
        }
    }
}

fn collect_results(
    mut tasks: Query<(Entity, &mut TrackedTask, &mut TaskOutcome<String>)>,
    mut commands: Commands,
) {
    for (entity, mut tracked, mut result) in &mut tasks {
        if let Some(Ok(payload)) = result.value.take() {
            tracked.outcome = Some(payload);
        }
        commands.entity(entity).remove::<TaskOutcome<String>>();
    }
}

fn publish_state(
    tasks: Query<(&TrackedTask, &TaskToken)>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<AsyncTaskUiState>,
) {
    let mut rows: Vec<TaskRow> = tasks
        .iter()
        .map(|(task, token)| {
            let (status, output) = if let Some(payload) = &task.outcome {
                ("Completed".into(), payload.clone())
            } else if bool::from(&token) {
                ("Canceled".into(), "result discarded via TaskToken".into())
            } else {
                ("Running".into(), "waiting on IoTaskPool...".into())
            };
            TaskRow {
                id: task.id,
                delay_ms: task.delay_ms,
                status,
                output,
            }
        })
        .collect();
    rows.sort_by_key(|row| row.id);
    writer.sync_all(pages, &AsyncTaskUiState { tasks: rows });
}

#[derive(Component)]
struct TrackedTask {
    id: u32,
    delay_ms: u64,
    outcome: Option<String>,
}

#[derive(Resource)]
struct NextTaskId(u32);

#[contract(Default, Eq)]
struct TaskRow {
    id: u32,
    delay_ms: u64,
    status: String,
    output: String,
}

#[ui_state(Default, Eq)]
struct AsyncTaskUiState {
    tasks: Vec<TaskRow>,
}

#[ui_event(Eq)]
struct SpawnTaskEvent {
    delay_ms: u64,
}

#[ui_event(Eq)]
struct CancelTaskEvent {
    id: u32,
}

#[ui_event(Eq)]
struct ClearFinishedEvent {}
