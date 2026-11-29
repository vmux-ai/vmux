use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use rkyv::{Archive, Deserialize as RkyvDeserialize, Serialize as RkyvSerialize};
use serde::{Deserialize, Serialize};
use vmux_app::gallery::Story;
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
struct StoryRowView {
    index: usize,
    name: String,
    category: String,
    selected: bool,
}

#[ui_state(Default, Eq)]
struct GalleryDemoUiState {
    filter: String,
    total_stories: usize,
    stories: Vec<StoryRowView>,
    selected_name: String,
    selected_category: String,
    metadata_ron: String,
}

#[ui_event(Eq)]
struct FilterStoriesEvent {
    query: String,
}

#[ui_event(Eq)]
struct SelectStoryEvent {
    index: usize,
}

#[derive(Resource, Default)]
struct GalleryDemoState {
    filter: String,
    selected: usize,
}

struct GalleryDemoPlugin;

impl Plugin for GalleryDemoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GalleryDemoState>()
            .add_plugins(UiPlugin::<
                GalleryDemoUiState,
                (FilterStoriesEvent, SelectStoryEvent),
            >::default())
            .add_observer(on_filter)
            .add_observer(on_select)
            .add_systems(Update, publish_gallery);
    }
}

fn on_filter(trigger: On<UiIpcInput<FilterStoriesEvent>>, mut state: ResMut<GalleryDemoState>) {
    state.filter = trigger.event().query.clone();
}

fn on_select(trigger: On<UiIpcInput<SelectStoryEvent>>, mut state: ResMut<GalleryDemoState>) {
    if trigger.event().index < Story::ALL.len() {
        state.selected = trigger.event().index;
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

fn publish_gallery(
    state: Res<GalleryDemoState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<GalleryDemoUiState>,
) {
    if !state.is_changed() && updated_pages.is_empty() {
        return;
    }
    let needle = state.filter.trim().to_ascii_lowercase();
    let stories: Vec<StoryRowView> = Story::ALL
        .iter()
        .enumerate()
        .filter(|(_, story)| {
            needle.is_empty()
                || story.name().to_ascii_lowercase().contains(&needle)
                || story.category().to_ascii_lowercase().contains(&needle)
        })
        .map(|(index, story)| StoryRowView {
            index,
            name: story.name().to_string(),
            category: story.category().to_string(),
            selected: index == state.selected,
        })
        .collect();
    let current = Story::ALL[state.selected.min(Story::ALL.len().saturating_sub(1))];

    for page in &pages {
        writer.push(
            page,
            GalleryDemoUiState {
                filter: state.filter.clone(),
                total_stories: Story::ALL.len(),
                stories: stories.clone(),
                selected_name: current.name().to_string(),
                selected_category: current.category().to_string(),
                metadata_ron: current.metadata_source().to_string(),
            },
        );
    }
}

#[component]
fn GalleryPageView() -> Element {
    let binding = use_ui_state::<GalleryDemoUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "root",
            h1 { "Vmux Component Gallery Catalog (vmux_gallery)" }
            p { class: "meta", "Stories: {state.stories.len()} / {state.total_stories} | Selected: {state.selected_name} ({state.selected_category})" }
            div { class: "row",
                input {
                    value: "{state.filter}",
                    placeholder: "Filter stories by name or category...",
                    oninput: move |event| {
                        let _ = send_ui_event(&FilterStoriesEvent { query: event.value() });
                    },
                }
            }
            div { class: "grid",
                ul {
                    for story in state.stories.iter() {
                        li { key: "{story.index}",
                            button {
                                class: if story.selected { "story active" } else { "story" },
                                onclick: {
                                    let index = story.index;
                                    move |_| {
                                        let _ = send_ui_event(&SelectStoryEvent { index });
                                    }
                                },
                                "{story.name}"
                            }
                        }
                    }
                }
                pre { class: "ron", "{state.metadata_ron}" }
            }
        }
    }
}

static GALLERY_PAGE: Page = Page {
    permissions: &[
        GalleryDemoUiState::PERMISSION,
        FilterStoriesEvent::PERMISSION,
        SelectStoryEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-gallery/", GalleryPageView).titled("Gallery")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;margin:12px 0}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}.grid{display:grid;grid-template-columns:240px 1fr;gap:16px}ul{list-style:none;padding:0;margin:0;display:flex;flex-direction:column;gap:6px;max-height:420px;overflow:auto}.story{width:100%;text-align:left;padding:8px 10px;border-radius:8px;border:1px solid #1f2937;background:#181b22;color:#f3f4f6;cursor:pointer}.story.active{border-color:#3b82f6;background:#1e3a8a}.ron{margin:0;background:#181b22;border:1px solid #1f2937;border-radius:8px;padding:12px;font-family:monospace;white-space:pre-wrap;max-height:420px;overflow:auto}.meta{color:#94a3b8;font-size:13px}";

fn main() {
    let mut config = WindowHostConfig::new("Vmux Gallery Catalog")
        .size(900, 580)
        .page(&GALLERY_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            GalleryDemoPlugin,
        ))
        .run();
}
