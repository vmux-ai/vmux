use std::time::Duration;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::{AsyncIoTask, AsyncIoTaskPlugin, TaskError};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves typed async IO completion by inserting the Ok component directly onto the task
// entity, or inserting TaskError<T> on Err.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: AsyncIoTaskPlugin").into(),
        width: 720,
        height: 520,
        startup_page: Some(&IO_TASK_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            AsyncIoTaskPlugin::<FetchedCount>::default(),
            IoTaskExamplePlugin,
        ))
        .run();
}

static IO_TASK_PAGE: Page = Page {
    url: "app://primitive-io-task/",
    component: IoTaskView,
    title: "IO Task",
    permissions: &[
        IoTaskUiState::PERMISSION,
        SpawnIoEvent::PERMISSION,
        ClearIoEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct IoTaskExamplePlugin;

impl Plugin for IoTaskExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<IoTaskUiState, (SpawnIoEvent, ClearIoEvent)>::default())
            .insert_resource(NextIoId(1))
            .add_systems(Startup, seed_io_tasks)
            .add_observer(on_spawn_io)
            .add_observer(on_clear_io)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn IoTaskView() -> Element {
    let binding = use_ui_state::<IoTaskUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "AsyncIoTaskPlugin<FetchedCount>" }
                p { class: "text-xs text-zinc-400",
                    "Materializes Ok(FetchedCount) as a component on the entity, or inserts TaskError<FetchedCount> when the async future fails."
                }
            }
            div { class: "flex flex-wrap gap-2",
                button {
                    class: "rounded-lg bg-emerald-600 hover:bg-emerald-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SpawnIoEvent { succeed: true });
                    },
                    "+ Spawn Ok(FetchedCount)"
                }
                button {
                    class: "rounded-lg bg-red-600 hover:bg-red-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SpawnIoEvent { succeed: false });
                    },
                    "+ Spawn Err(TaskError)"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ClearIoEvent {});
                    },
                    "Clear Completed"
                }
            }
            div { class: "space-y-2",
                if state.rows.is_empty() {
                    div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 text-sm text-zinc-400",
                        "No IO tasks yet."
                    }
                }
                for row in state.rows {
                    div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-4 py-3",
                        div { class: "flex items-center gap-3",
                            span { class: "text-sm font-mono text-zinc-200", "AsyncIoTask #{row.id}" }
                            span { class: "text-xs font-mono text-zinc-400", "{row.detail}" }
                        }
                        span {
                            class: match row.status.as_str() {
                                "Ok" => "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs font-medium text-emerald-300",
                                "Err" => "rounded-full bg-red-600/25 border border-red-500/40 px-2.5 py-0.5 text-xs font-medium text-red-300",
                                _ => "rounded-full bg-blue-600/25 border border-blue-500/40 px-2.5 py-0.5 text-xs font-medium text-blue-300",
                            },
                            "{row.status}"
                        }
                    }
                }
            }
        }
    }
}

fn spawn_io_entity(commands: &mut Commands, next_id: &mut NextIoId, succeed: bool) {
    let id = next_id.0;
    next_id.0 += 1;
    let task = if succeed {
        let count = 40 + id as usize * 2;
        AsyncIoTask::spawn(async move {
            std::thread::sleep(Duration::from_millis(250));
            Ok::<_, String>(FetchedCount(count))
        })
    } else {
        AsyncIoTask::spawn(async move {
            std::thread::sleep(Duration::from_millis(250));
            Err::<FetchedCount, String>(format!("upstream timeout on request #{id}"))
        })
    };
    commands.spawn((TrackedIo(id), task));
}

fn seed_io_tasks(mut next_id: ResMut<NextIoId>, mut commands: Commands) {
    spawn_io_entity(&mut commands, &mut next_id, true);
    spawn_io_entity(&mut commands, &mut next_id, false);
}

fn on_spawn_io(
    trigger: On<UiEvent<SpawnIoEvent>>,
    mut next_id: ResMut<NextIoId>,
    mut commands: Commands,
) {
    spawn_io_entity(&mut commands, &mut next_id, trigger.event().succeed);
}

fn on_clear_io(
    _trigger: On<UiEvent<ClearIoEvent>>,
    finished: Query<Entity, (With<TrackedIo>, Without<AsyncIoTask<FetchedCount>>)>,
    mut commands: Commands,
) {
    for entity in &finished {
        commands.entity(entity).despawn();
    }
}

type TrackedIoQuery<'a> = (
    &'a TrackedIo,
    Option<&'a FetchedCount>,
    Option<&'a TaskError<FetchedCount>>,
);

fn publish_state(
    tasks: Query<TrackedIoQuery<'_>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<IoTaskUiState>,
) {
    let mut rows: Vec<IoRow> = tasks
        .iter()
        .map(|(tracked, count, error)| {
            let (status, detail) = if let Some(count) = count {
                ("Ok".into(), format!("FetchedCount({})", count.0))
            } else if let Some(error) = error {
                ("Err".into(), format!("TaskError: {error}"))
            } else {
                ("Pending".into(), "running on IoTaskPool...".into())
            };
            IoRow {
                id: tracked.0,
                status,
                detail,
            }
        })
        .collect();
    rows.sort_by_key(|row| row.id);
    writer.sync_all(pages, &IoTaskUiState { rows });
}

#[derive(Component, Debug)]
struct FetchedCount(usize);

#[derive(Component)]
struct TrackedIo(u32);

#[derive(Resource)]
struct NextIoId(u32);

#[contract(Default, Eq)]
struct IoRow {
    id: u32,
    status: String,
    detail: String,
}

#[ui_state(Default, Eq)]
struct IoTaskUiState {
    rows: Vec<IoRow>,
}

#[ui_event(Eq)]
struct SpawnIoEvent {
    succeed: bool,
}

#[ui_event(Eq)]
struct ClearIoEvent {}
