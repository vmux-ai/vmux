use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::bookmark::{Bookmark, BookmarkOrder, BookmarkStorePlugin, PageMetadata, Pin, Uuid};
use vmux_app::host::{ActiveProfile, Paths, Profile, ProfileDirectories, StateDirectory};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a bookmark manager backed by a temporary profile bookmarks.ron store.
    let temp = tempfile::tempdir().unwrap();
    let paths = Paths::from((Profile::from("demo"), temp.path().to_path_buf()));
    let store_path = PathBuf::from(StateDirectory(&paths))
        .join("bookmarks.ron")
        .display()
        .to_string();

    let mut config = DesktopConfig {
        title: ("Vmux Bookmarks").into(),
        width: 820,
        height: 560,
        startup_page: Some(&BOOKMARK_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(BookmarkDemoState {
            _temp: temp,
            store_path,
            next_order: 0,
            status: String::from("Ready — edits auto-save to temp bookmarks.ron"),
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            BookmarkDemoPlugin,
        ))
        .run();
}

static BOOKMARK_PAGE: Page = Page {
    url: "app://feature-bookmark/",
    component: BookmarkPageView,
    title: "Bookmarks",
    permissions: &[
        BookmarkDemoUiState::PERMISSION,
        AddBookmarkEvent::PERMISSION,
        TogglePinEvent::PERMISSION,
        RemoveBookmarkEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Composes BookmarkStorePlugin with UI observers for adding, pinning, and removing items.
struct BookmarkDemoPlugin;

impl Plugin for BookmarkDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(
            (
                BookmarkStorePlugin,
                UiPlugin::<
                    BookmarkDemoUiState,
                    (AddBookmarkEvent, TogglePinEvent, RemoveBookmarkEvent),
                >::default(),
            ),
        )
        .add_systems(PreStartup, seed_temp_profile)
        .add_systems(Startup, seed_bookmarks)
        .add_observer(on_add_bookmark)
        .add_observer(on_toggle_pin)
        .add_observer(on_remove_bookmark)
        .add_systems(Update, publish_bookmarks);
    }
}

#[component]
fn BookmarkPageView() -> Element {
    let binding = use_ui_state::<BookmarkDemoUiState>();
    let state = binding.state.read().clone();
    let mut title_draft = use_signal(String::new);
    let mut url_draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Bookmarks (vmux_bookmark)" }
            div { class: "space-y-1 text-sm text-zinc-400",
                p { "Store: {state.store_path}" }
                p { "{state.status}" }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{title_draft}",
                    placeholder: "Title",
                    oninput: move |event| title_draft.set(event.value()),
                }
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{url_draft}",
                    placeholder: "https://example.com",
                    oninput: move |event| url_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&AddBookmarkEvent {
                            title: title_draft(),
                            url: url_draft(),
                        });
                        title_draft.set(String::new());
                        url_draft.set(String::new());
                    },
                    "Add"
                }
            }
            ul { class: "space-y-2",
                for item in state.items.iter() {
                    li {
                        key: "{item.id}",
                        class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2.5",
                        div { class: "text-sm",
                            strong { class: "font-medium text-zinc-100",
                                if item.pinned { "[PIN] " }
                                "{item.title}"
                            }
                            span { class: "text-zinc-400", " — {item.url}" }
                        }
                        div { class: "flex gap-1.5",
                            button {
                                class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                                onclick: {
                                    let id = item.id.clone();
                                    move |_| {
                                        let _ = send_ui_event(&TogglePinEvent { id: id.clone() });
                                    }
                                },
                                if item.pinned { "Unpin" } else { "Pin" }
                            }
                            button {
                                class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-200 cursor-pointer",
                                onclick: {
                                    let id = item.id.clone();
                                    move |_| {
                                        let _ = send_ui_event(&RemoveBookmarkEvent { id: id.clone() });
                                    }
                                },
                                "Remove"
                            }
                        }
                    }
                }
            }
        }
    }
}

// Registers an active temp profile so BookmarkStorePlugin knows where to save.
fn seed_temp_profile(state: Res<BookmarkDemoState>, mut commands: Commands) {
    let profile = Profile::from("demo");
    let paths = Paths::from((profile.clone(), state._temp.path().to_path_buf()));
    commands.spawn((
        Name::new("Demo profile"),
        ActiveProfile(profile),
        ProfileDirectories(paths),
    ));
}

fn seed_bookmarks(mut state: ResMut<BookmarkDemoState>, mut commands: Commands) {
    let seeds = [
        ("Vmux Framework", "https://vmux.ai/docs/framework", true),
        ("Bevy Engine", "https://bevyengine.org", false),
    ];
    for (title, url, pinned) in seeds {
        let order = state.next_order;
        state.next_order += 1;
        let id = Uuid(uuid::Uuid::new_v4().to_string());
        let metadata = PageMetadata {
            title: title.to_string(),
            url: url.to_string(),
            ..Default::default()
        };
        if pinned {
            commands.spawn((Pin, id, BookmarkOrder(order), metadata));
        } else {
            commands.spawn((Bookmark, id, BookmarkOrder(order), metadata));
        }
    }
}

fn on_add_bookmark(
    trigger: On<UiEvent<AddBookmarkEvent>>,
    mut state: ResMut<BookmarkDemoState>,
    mut commands: Commands,
) {
    let url = trigger.event().url.trim();
    if url.is_empty() {
        return;
    }
    let title = trigger.event().title.trim();
    let title = if title.is_empty() { url } else { title };
    let order = state.next_order;
    state.next_order += 1;
    commands.spawn((
        Bookmark,
        Uuid(uuid::Uuid::new_v4().to_string()),
        BookmarkOrder(order),
        PageMetadata {
            title: title.to_string(),
            url: url.to_string(),
            ..Default::default()
        },
    ));
    state.status = format!("Added bookmark: {title}");
}

fn on_toggle_pin(
    trigger: On<UiEvent<TogglePinEvent>>,
    entries: BookmarkPinLookup,
    mut state: ResMut<BookmarkDemoState>,
    mut commands: Commands,
) {
    let target = trigger.event().id.as_str();
    for (entity, id, is_pinned) in &entries {
        if id.0 == target {
            if is_pinned {
                commands.entity(entity).remove::<Pin>().insert(Bookmark);
                state.status = format!("Unpinned {target}");
            } else {
                commands.entity(entity).remove::<Bookmark>().insert(Pin);
                state.status = format!("Pinned {target}");
            }
            return;
        }
    }
}

fn on_remove_bookmark(
    trigger: On<UiEvent<RemoveBookmarkEvent>>,
    entries: BookmarkEntityLookup,
    mut state: ResMut<BookmarkDemoState>,
    mut commands: Commands,
) {
    let target = trigger.event().id.as_str();
    for (entity, id) in &entries {
        if id.0 == target {
            commands.entity(entity).despawn();
            state.status = format!("Removed {target}");
            return;
        }
    }
}

fn publish_bookmarks(
    state: Res<BookmarkDemoState>,
    entries: BookmarkRowsQuery,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<BookmarkDemoUiState>,
) {
    let mut items: Vec<BookmarkRowView> = entries
        .iter()
        .map(|(id, metadata, order, pinned)| BookmarkRowView {
            id: id.0.clone(),
            title: metadata.title.clone(),
            url: metadata.url.clone(),
            pinned,
            order: order.0,
        })
        .collect();
    items.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| a.order.cmp(&b.order)));
    writer.sync_all(
        pages,
        &BookmarkDemoUiState {
            store_path: state.store_path.clone(),
            items,
            status: state.status.clone(),
        },
    );
}

type BookmarkFilter = Or<(With<Pin>, With<Bookmark>)>;
type BookmarkPinLookup<'w, 's> = Query<'w, 's, (Entity, &'static Uuid, Has<Pin>), BookmarkFilter>;
type BookmarkEntityLookup<'w, 's> = Query<'w, 's, (Entity, &'static Uuid), BookmarkFilter>;
type BookmarkRowsQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static Uuid,
        &'static PageMetadata,
        &'static BookmarkOrder,
        Has<Pin>,
    ),
    BookmarkFilter,
>;

#[contract(Default, Eq)]
struct BookmarkRowView {
    id: String,
    title: String,
    url: String,
    pinned: bool,
    order: u32,
}

#[ui_state(Default, Eq)]
struct BookmarkDemoUiState {
    store_path: String,
    items: Vec<BookmarkRowView>,
    status: String,
}

#[ui_event(Eq)]
struct AddBookmarkEvent {
    title: String,
    url: String,
}

#[ui_event(Eq)]
struct TogglePinEvent {
    id: String,
}

#[ui_event(Eq)]
struct RemoveBookmarkEvent {
    id: String,
}

#[derive(Resource)]
struct BookmarkDemoState {
    _temp: tempfile::TempDir,
    store_path: String,
    next_order: u32,
    status: String,
}
