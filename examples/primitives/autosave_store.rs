use std::path::PathBuf;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use dioxus::prelude::*;
use moonshine_save::prelude::Save;
use vmux_app::ecs::time::BackoffPolicy;
use vmux_app::prelude::*;
use vmux_app::store::{
    AutoSave, AutoSavePlugin, AutoSavePolicy, SchemaPlugin, State, StorePath, StoreWriteRequest,
    StoreWriteResult,
};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves persistence boilerplate by auto-detecting mutations on tracked components and
// flushing debounced disk writes without manual dirty flags.
fn main() {
    let temp_dir = tempfile::tempdir().unwrap();
    let store_path = temp_dir.path().join("notes.txt");
    let mut config = DesktopConfig::new("ECS Primitive: AutoSave Store")
        .size(720, 520)
        .page(&AUTOSAVE_PAGE)
        .stylesheet(vmux_examples::STYLESHEET);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }
    App::new()
        .insert_resource(StoreBootstrap {
            _temp: temp_dir,
            path: store_path,
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            SchemaPlugin::<NoteStore>::default(),
            AutoSavePlugin::<NoteStore>::default(),
            AutoSaveExamplePlugin,
        ))
        .run();
}

static AUTOSAVE_PAGE: Page = Page::pane("app://primitive-autosave/", AutoSaveView)
    .titled("AutoSave Store")
    .with_permissions(&[
        AutoSaveUiState::PERMISSION,
        AddNoteEvent::PERMISSION,
        BumpNoteEvent::PERMISSION,
    ]);

struct AutoSaveExamplePlugin;

impl Plugin for AutoSaveExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<AutoSaveUiState, (AddNoteEvent, BumpNoteEvent)>::default())
            .add_systems(Startup, seed_store)
            .add_observer(handle_write)
            .add_observer(on_add_note)
            .add_observer(on_bump_note)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn AutoSaveView() -> Element {
    let binding = use_ui_state::<AutoSaveUiState>();
    let state = binding.state.read().clone();
    let mut draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "AutoSavePlugin<NoteStore>" }
                p { class: "text-xs text-zinc-400",
                    "Mutating tracked Note/Title components automatically marks the store Dirty and flushes to disk after a 500ms debounce window."
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 flex items-center justify-between",
                div { class: "space-y-1",
                    div { class: "text-xs text-zinc-400", "Store State" }
                    div { class: "text-sm font-mono text-zinc-200",
                        "saved rev: {state.saved_rev} | dirty rev: {state.dirty_rev}"
                    }
                }
                span {
                    class: if state.dirty {
                        "rounded-full bg-amber-600/25 border border-amber-500/40 px-3 py-1 text-xs font-medium text-amber-300"
                    } else {
                        "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-3 py-1 text-xs font-medium text-emerald-300"
                    },
                    if state.dirty { "Dirty (debouncing...)" } else { "Clean (saved)" }
                }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{draft}",
                    placeholder: "Add tracked note title",
                    oninput: move |event| draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let title = draft();
                        if !title.trim().is_empty() {
                            let _ = send_ui_event(&AddNoteEvent { title });
                            draft.set(String::new());
                        }
                    },
                    "Add Note"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&BumpNoteEvent {});
                    },
                    "Mutate First Note"
                }
            }
            div { class: "grid grid-cols-2 gap-4",
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                    h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "In-Memory ECS Entities" }
                    ul { class: "space-y-1 text-sm text-zinc-200",
                        for title in state.notes {
                            li { class: "rounded bg-zinc-950 px-2.5 py-1.5 font-mono text-xs", "{title}" }
                        }
                    }
                }
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                    h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Disk File Snapshot" }
                    pre { class: "rounded bg-zinc-950 p-2.5 font-mono text-xs text-emerald-300 whitespace-pre-wrap",
                        if state.disk_contents.is_empty() { "(waiting for first flush)" } else { "{state.disk_contents}" }
                    }
                }
            }
        }
    }
}

fn seed_store(bootstrap: Res<StoreBootstrap>, mut commands: Commands) {
    commands.spawn((
        AutoSave::<NoteStore>::default(),
        StorePath::new(bootstrap.path.clone()),
        AutoSavePolicy::new(
            Duration::from_millis(500),
            Some(Duration::from_secs(2)),
            BackoffPolicy::exponential(Duration::from_secs(1), Duration::from_secs(8)),
        ),
    ));
    commands.spawn((Note, Title("Initial draft".into())));
}

// Writes tracked entities on StoreWriteRequest and reports completion to AutoSavePlugin.
fn handle_write(
    request: On<StoreWriteRequest<NoteStore>>,
    notes: Query<&Title, With<Note>>,
    mut commands: Commands,
) {
    let mut lines: Vec<&str> = notes.iter().map(|title| title.0.as_str()).collect();
    lines.sort();
    let payload = lines.join("\n");
    let result = match std::fs::write(&request.path, payload) {
        Ok(()) => StoreWriteResult::<NoteStore>::ok(request.entity, request.revision),
        Err(error) => {
            StoreWriteResult::<NoteStore>::err(request.entity, request.revision, error.to_string())
        }
    };
    commands.trigger(result);
}

fn on_add_note(trigger: On<UiEvent<AddNoteEvent>>, mut commands: Commands) {
    let title = trigger.event().title.trim();
    if !title.is_empty() {
        commands.spawn((Note, Title(title.to_string())));
    }
}

fn on_bump_note(_trigger: On<UiEvent<BumpNoteEvent>>, mut notes: Query<&mut Title, With<Note>>) {
    if let Some(mut first) = notes.iter_mut().next() {
        first.0.push_str(" (edited)");
    }
}

fn publish_state(
    stores: Query<(&State, &StorePath), With<AutoSave<NoteStore>>>,
    notes: Query<&Title, With<Note>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<AutoSaveUiState>,
) {
    let Ok((state, path)) = stores.single() else {
        return;
    };
    let mut titles: Vec<String> = notes.iter().map(|title| title.0.clone()).collect();
    titles.sort();
    let disk_contents = std::fs::read_to_string(&path.0).unwrap_or_default();
    writer.sync_all(
        pages,
        &AutoSaveUiState {
            dirty: state.dirty.is_some(),
            saved_rev: state
                .loaded
                .map_or_else(|| "-".into(), |rev| rev.to_string()),
            dirty_rev: state
                .dirty
                .map_or_else(|| "-".into(), |rev| rev.to_string()),
            notes: titles,
            disk_contents,
        },
    );
}

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(Save)]
struct Note;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
struct Title(String);

#[vmux_store::store(track; Note, Title)]
struct NoteStore;

#[derive(Resource)]
struct StoreBootstrap {
    _temp: tempfile::TempDir,
    path: PathBuf,
}

#[ui_state(Default, Eq)]
struct AutoSaveUiState {
    dirty: bool,
    saved_rev: String,
    dirty_rev: String,
    notes: Vec<String>,
    disk_contents: String,
}

#[ui_event(Eq)]
struct AddNoteEvent {
    title: String,
}

#[ui_event(Eq)]
struct BumpNoteEvent {}
