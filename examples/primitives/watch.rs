use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::watch::{FileWatch, FileWatchEvent, FileWatchPlugin, FileWatchSet, Watching};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves cross-platform filesystem watching as an ECS entity component, streaming
// typed FileWatchEvent messages whenever watched files change on disk.
fn main() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().to_path_buf();
    let mut config = DesktopConfig {
        title: ("ECS Primitive: FileWatchPlugin").into(),
        width: 760,
        height: 520,
        startup_page: Some(&WATCH_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .insert_resource(WatchBootstrap {
            _temp: directory,
            root,
            next_file: 1,
            files: Vec::new(),
            events: Vec::new(),
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            FileWatchPlugin,
            WatchExamplePlugin,
        ))
        .run();
}

static WATCH_PAGE: Page = Page {
    url: "app://primitive-watch/",
    component: WatchView,
    title: "File Watch",
    permissions: &[
        WatchUiState::PERMISSION,
        CreateFileEvent::PERMISSION,
        ModifyFileEvent::PERMISSION,
        DeleteFileEvent::PERMISSION,
        ClearWatchLogEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct WatchExamplePlugin;

impl Plugin for WatchExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            WatchUiState,
            (
                CreateFileEvent,
                ModifyFileEvent,
                DeleteFileEvent,
                ClearWatchLogEvent,
            ),
        >::default())
            .add_systems(Startup, seed_watch)
            .add_observer(on_create_file)
            .add_observer(on_modify_file)
            .add_observer(on_delete_file)
            .add_observer(on_clear_log)
            .add_systems(
                Update,
                (collect_events.after(FileWatchSet::Reconcile), publish_state).chain(),
            );
    }
}

#[component]
fn WatchView() -> Element {
    let binding = use_ui_state::<WatchUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "FileWatchPlugin" }
                p { class: "text-xs text-zinc-400",
                    "Watches a real temporary directory via FileWatch::non_recursive and streams FileWatchEvent messages on create, modify, and delete."
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 flex items-center justify-between gap-4",
                div { class: "min-w-0",
                    div { class: "text-xs text-zinc-400", "Watched Directory" }
                    div { class: "text-xs font-mono text-zinc-200 truncate mt-1", "{state.directory}" }
                }
                span {
                    class: if state.watching {
                        "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-3 py-1 text-xs font-medium text-emerald-300 shrink-0"
                    } else {
                        "rounded-full bg-amber-600/25 border border-amber-500/40 px-3 py-1 text-xs font-medium text-amber-300 shrink-0"
                    },
                    if state.watching { "Watching" } else { "Starting..." }
                }
            }
            div { class: "flex flex-wrap gap-2",
                button {
                    class: "rounded-lg bg-emerald-600 hover:bg-emerald-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&CreateFileEvent {});
                    },
                    "+ Create File"
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ModifyFileEvent {});
                    },
                    "Modify Latest"
                }
                button {
                    class: "rounded-lg bg-red-600 hover:bg-red-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&DeleteFileEvent {});
                    },
                    "Delete Latest"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ClearWatchLogEvent {});
                    },
                    "Clear Log"
                }
            }
            div { class: "grid grid-cols-2 gap-4",
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                    h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Files On Disk" }
                    if state.files.is_empty() {
                        p { class: "text-xs text-zinc-500", "Click Create File to write into the watched directory." }
                    } else {
                        ul { class: "space-y-1.5 text-xs font-mono text-zinc-200",
                            for name in state.files {
                                li { class: "rounded bg-zinc-950 px-2.5 py-1.5", "{name}" }
                            }
                        }
                    }
                }
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                    h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "FileWatchEvent Stream" }
                    if state.events.is_empty() {
                        p { class: "text-xs text-zinc-500", "Waiting for filesystem events..." }
                    } else {
                        ul { class: "space-y-1.5 text-xs font-mono text-blue-300",
                            for event in state.events {
                                li { class: "rounded bg-zinc-950 px-2.5 py-1.5", "{event}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn seed_watch(bootstrap: Res<WatchBootstrap>, mut commands: Commands) {
    commands.spawn((WatchedDir, FileWatch::non_recursive(&bootstrap.root)));
}

fn on_create_file(_trigger: On<UiEvent<CreateFileEvent>>, mut state: ResMut<WatchBootstrap>) {
    let id = state.next_file;
    state.next_file += 1;
    let name = format!("note-{id}.txt");
    let path = state.root.join(&name);
    if std::fs::write(&path, format!("hello vmux #{id}\n")).is_ok() {
        state.files.push(name);
    }
}

fn on_modify_file(_trigger: On<UiEvent<ModifyFileEvent>>, state: Res<WatchBootstrap>) {
    if let Some(name) = state.files.last() {
        let path = state.root.join(name);
        let mut content = std::fs::read_to_string(&path).unwrap_or_default();
        content.push_str("updated\n");
        let _ = std::fs::write(&path, content);
    }
}

fn on_delete_file(_trigger: On<UiEvent<DeleteFileEvent>>, mut state: ResMut<WatchBootstrap>) {
    if let Some(name) = state.files.pop() {
        let _ = std::fs::remove_file(state.root.join(name));
    }
}

fn on_clear_log(_trigger: On<UiEvent<ClearWatchLogEvent>>, mut state: ResMut<WatchBootstrap>) {
    state.events.clear();
}

// Records incoming FileWatchEvent messages emitted by FileWatchPlugin.
fn collect_events(mut reader: MessageReader<FileWatchEvent>, mut state: ResMut<WatchBootstrap>) {
    for event in reader.read() {
        for path in &event.paths {
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("<dir>");
            state.events.push(format!("{:?}: {label}", event.kind));
        }
    }
}

fn publish_state(
    state: Res<WatchBootstrap>,
    watching: Query<(), (With<WatchedDir>, With<Watching>)>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<WatchUiState>,
) {
    writer.sync_all(
        pages,
        &WatchUiState {
            directory: state.root.display().to_string(),
            watching: !watching.is_empty(),
            files: state.files.clone(),
            events: state.events.clone(),
        },
    );
}

#[derive(Component)]
struct WatchedDir;

#[derive(Resource)]
struct WatchBootstrap {
    _temp: tempfile::TempDir,
    root: PathBuf,
    next_file: u32,
    files: Vec<String>,
    events: Vec<String>,
}

#[ui_state(Default, Eq)]
struct WatchUiState {
    directory: String,
    watching: bool,
    files: Vec<String>,
    events: Vec<String>,
}

#[ui_event(Eq)]
struct CreateFileEvent {}

#[ui_event(Eq)]
struct ModifyFileEvent {}

#[ui_event(Eq)]
struct DeleteFileEvent {}

#[ui_event(Eq)]
struct ClearWatchLogEvent {}
