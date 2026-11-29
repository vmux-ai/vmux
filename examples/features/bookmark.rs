use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
use vmux_app::bookmark::{Bookmark, BookmarkOrder, BookmarkStorePlugin, PageMetadata, Pin, Uuid};
use vmux_app::ecs::profile::{ActiveProfile, Profile, ProfileDirectories, ProfilePaths};
use vmux_app::prelude::*;

#[derive(
    Archive,
    RkyvSerialize,
    RkyvDeserialize,
    Serialize,
    Deserialize,
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
)]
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

struct BookmarkDemoPlugin;

impl Plugin for BookmarkDemoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LastBookmarkProjection>()
            .add_plugins((
                BookmarkStorePlugin,
                UiPlugin::<
                    BookmarkDemoUiState,
                    (AddBookmarkEvent, TogglePinEvent, RemoveBookmarkEvent),
                >::default(),
            ))
            .add_systems(PreStartup, seed_temp_profile)
            .add_systems(Startup, seed_bookmarks)
            .add_observer(on_add_bookmark)
            .add_observer(on_toggle_pin)
            .add_observer(on_remove_bookmark)
            .add_systems(Update, publish_bookmarks);
    }
}

fn seed_temp_profile(state: Res<BookmarkDemoState>, mut commands: Commands) {
    let profile = Profile::named("demo");
    let paths = ProfilePaths::at(profile.clone(), state._temp.path().to_path_buf());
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
    trigger: On<UiIpcInput<AddBookmarkEvent>>,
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

fn on_toggle_pin(
    trigger: On<UiIpcInput<TogglePinEvent>>,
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
    trigger: On<UiIpcInput<RemoveBookmarkEvent>>,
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

type ReadyOrUpdatedPages<'w, 's> = Query<
    'w,
    's,
    (),
    (
        With<HostedPage>,
        With<UiIpcReady>,
        Or<(
            Added<UiIpcReady>,
            Changed<UiIpcGeneration>,
            Changed<UiIpcNavigationRevision>,
            Changed<UiIpcEpoch>,
        )>,
    ),
>;

#[derive(Resource, Default)]
struct LastBookmarkProjection(Option<BookmarkDemoUiState>);

fn publish_bookmarks(
    state: Res<BookmarkDemoState>,
    entries: BookmarkRowsQuery,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut last: ResMut<LastBookmarkProjection>,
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
    let next = BookmarkDemoUiState {
        store_path: state.store_path.clone(),
        items,
        status: state.status.clone(),
    };
    if last.0.as_ref() == Some(&next) && updated_pages.is_empty() {
        return;
    }
    last.0 = Some(next.clone());
    for page in &pages {
        writer.push(page, next.clone());
    }
}

#[component]
fn BookmarkPageView() -> Element {
    let binding = use_ui_state::<BookmarkDemoUiState>();
    let state = binding.state.read().clone();
    let mut title_draft = use_signal(String::new);
    let mut url_draft = use_signal(String::new);
    rsx! {
        div { class: "root",
            h1 { "Vmux Bookmarks (vmux_bookmark)" }
            p { class: "meta", "Store: {state.store_path}" }
            p { class: "meta", "{state.status}" }
            div { class: "row",
                input {
                    value: "{title_draft}",
                    placeholder: "Title",
                    oninput: move |event| title_draft.set(event.value()),
                }
                input {
                    value: "{url_draft}",
                    placeholder: "https://example.com",
                    oninput: move |event| url_draft.set(event.value()),
                }
                button {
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
            ul {
                for item in state.items.iter() {
                    li { key: "{item.id}",
                        div {
                            strong {
                                if item.pinned { "[PIN] " }
                                "{item.title}"
                            }
                            span { class: "meta", " — {item.url}" }
                        }
                        div { class: "actions",
                            button {
                                onclick: {
                                    let id = item.id.clone();
                                    move |_| {
                                        let _ = send_ui_event(&TogglePinEvent { id: id.clone() });
                                    }
                                },
                                if item.pinned { "Unpin" } else { "Pin" }
                            }
                            button {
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

static BOOKMARK_PAGE: Page = Page {
    permissions: &[
        BookmarkDemoUiState::PERMISSION,
        AddBookmarkEvent::PERMISSION,
        TogglePinEvent::PERMISSION,
        RemoveBookmarkEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-bookmark/", BookmarkPageView).titled("Bookmarks")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;margin:12px 0}.actions{display:flex;gap:6px}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}ul{list-style:none;padding:0;display:flex;flex-direction:column;gap:8px}li{background:#181b22;border:1px solid #1f2937;border-radius:8px;padding:10px 12px;display:flex;justify-content:space-between;align-items:center}.meta{color:#94a3b8;font-size:13px}";

fn main() {
    let temp = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::at(Profile::named("demo"), temp.path().to_path_buf());
    let store_path = paths.profile().join("bookmarks.ron").display().to_string();

    let mut config = WindowHostConfig::new("Vmux Bookmarks")
        .size(820, 560)
        .page(&BOOKMARK_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .insert_resource(BookmarkDemoState {
            _temp: temp,
            store_path,
            next_order: 0,
            status: String::from("Ready — edits auto-save to temp bookmarks.ron"),
        })
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            BookmarkDemoPlugin,
        ))
        .run();
}
