use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::{SelectRequest, Selected, SelectionPlugin};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves mutually-exclusive item selection per UI scope (e.g. sidebar files vs open tabs)
// without manual deselection bugs.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: SelectionPlugin").into(),
        width: 680,
        height: 480,
        startup_page: Some(&SELECTION_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            SelectionPlugin::<FileList>::default(),
            SelectionExamplePlugin,
        ))
        .run();
}

static SELECTION_PAGE: Page = Page {
    url: "app://primitive-selection/",
    component: SelectionView,
    title: "Selection",
    permissions: &[
        SelectionUiState::PERMISSION,
        PickItemEvent::PERMISSION,
        ClearSelectionEvent::PERMISSION,
        AddItemEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct SelectionExamplePlugin;

impl Plugin for SelectionExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            SelectionUiState,
            (PickItemEvent, ClearSelectionEvent, AddItemEvent),
        >::default())
            .add_systems(Startup, seed_items)
            .add_observer(on_pick)
            .add_observer(on_clear)
            .add_observer(on_add)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn SelectionView() -> Element {
    let binding = use_ui_state::<SelectionUiState>();
    let state = binding.state.read().clone();
    let mut draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "SelectionPlugin<FileList>" }
                p { class: "text-xs text-zinc-400",
                    "Guarantees at most one Selected<FileList> entity inside the Sidebar scope. Picking any file automatically clears the previous selection."
                }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{draft}",
                    placeholder: "Add file (e.g. gamma.rs)",
                    oninput: move |event| draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let name = draft();
                        if !name.trim().is_empty() {
                            let _ = send_ui_event(&AddItemEvent { name });
                            draft.set(String::new());
                        }
                    },
                    "Add File"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-2 text-sm font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ClearSelectionEvent {});
                    },
                    "Clear"
                }
            }
            div { class: "space-y-2",
                for item in state.items {
                    div {
                        class: if item.selected {
                            "flex items-center justify-between rounded-lg border border-blue-500/70 bg-blue-950/40 px-4 py-3 cursor-pointer"
                        } else {
                            "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 hover:bg-zinc-800/80 px-4 py-3 cursor-pointer"
                        },
                        onclick: {
                            let id = item.id;
                            move |_| {
                                let _ = send_ui_event(&PickItemEvent { id });
                            }
                        },
                        span { class: "text-sm font-mono text-zinc-100", "{item.name}" }
                        if item.selected {
                            span { class: "rounded-full bg-blue-600/30 border border-blue-500/50 px-2.5 py-0.5 text-xs font-medium text-blue-200",
                                "Selected<FileList>"
                            }
                        } else {
                            span { class: "text-xs text-zinc-500", "Click to select" }
                        }
                    }
                }
            }
        }
    }
}

fn seed_items(mut commands: Commands, mut select: MessageWriter<SelectRequest<FileList>>) {
    let alpha = commands.spawn((FileItem(1), Name::new("alpha.rs"))).id();
    commands.spawn((
        Name::new("Sidebar"),
        FileScopeRoot,
        Children::spawn((
            WithOneRelated(alpha),
            SpawnIter(
                [(2, "beta.rs"), (3, "main.rs")]
                    .into_iter()
                    .map(|(id, name)| (FileItem(id), Name::new(name))),
            ),
        )),
    ));
    commands.insert_resource(NextFileId(4));
    select.write(SelectRequest::<FileList>::select(alpha));
}

fn on_pick(
    trigger: On<UiEvent<PickItemEvent>>,
    items: Query<(Entity, &FileItem)>,
    mut select: MessageWriter<SelectRequest<FileList>>,
) {
    let wanted = trigger.event().id;
    if let Some((entity, _)) = items.iter().find(|(_, item)| item.0 == wanted) {
        select.write(SelectRequest::<FileList>::select(entity));
    }
}

fn on_clear(
    _trigger: On<UiEvent<ClearSelectionEvent>>,
    roots: Query<Entity, With<FileScopeRoot>>,
    mut select: MessageWriter<SelectRequest<FileList>>,
) {
    if let Ok(root) = roots.single() {
        select.write(SelectRequest::<FileList>::clear(Some(root)));
    }
}

fn on_add(
    trigger: On<UiEvent<AddItemEvent>>,
    roots: Query<Entity, With<FileScopeRoot>>,
    mut next_id: ResMut<NextFileId>,
    mut commands: Commands,
) {
    let name = trigger.event().name.trim();
    let Ok(root) = roots.single() else {
        return;
    };
    if name.is_empty() {
        return;
    }
    let id = next_id.0;
    next_id.0 += 1;
    commands.spawn((FileItem(id), Name::new(name.to_string()), ChildOf(root)));
}

fn publish_state(
    items: Query<(&FileItem, &Name, Option<&Selected<FileList>>)>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<SelectionUiState>,
) {
    let mut rows: Vec<FileRow> = items
        .iter()
        .map(|(item, name, selected)| FileRow {
            id: item.0,
            name: name.as_str().to_string(),
            selected: selected.is_some(),
        })
        .collect();
    rows.sort_by_key(|row| row.id);
    writer.sync_all(pages, &SelectionUiState { items: rows });
}

#[derive(Clone, Copy)]
struct FileList;

#[derive(Component)]
struct FileScopeRoot;

#[derive(Component)]
struct FileItem(u32);

#[derive(Resource)]
struct NextFileId(u32);

#[contract(Default, Eq)]
struct FileRow {
    id: u32,
    name: String,
    selected: bool,
}

#[ui_state(Default, Eq)]
struct SelectionUiState {
    items: Vec<FileRow>,
}

#[ui_event(Eq)]
struct PickItemEvent {
    id: u32,
}

#[ui_event(Eq)]
struct ClearSelectionEvent {}

#[ui_event(Eq)]
struct AddItemEvent {
    name: String,
}
