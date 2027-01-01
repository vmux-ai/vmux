use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::gallery::{Story, StoryDefinition};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    let mut config = DesktopConfig {
        title: ("Vmux Gallery Catalog").into(),
        width: 900,
        height: 580,
        startup_page: Some(&GALLERY_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            GalleryDemoPlugin,
        ))
        .run();
}

static GALLERY_PAGE: Page = Page {
    url: "app://feature-gallery/",
    component: GalleryPageView,
    title: "Gallery",
    permissions: &[
        GalleryDemoUiState::PERMISSION,
        FilterStoriesEvent::PERMISSION,
        SelectStoryEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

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

#[component]
fn GalleryPageView() -> Element {
    let binding = use_ui_state::<GalleryDemoUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Component Gallery Catalog (vmux_gallery)" }
            p { class: "text-sm text-zinc-400", "Stories: {state.stories.len()} / {state.total_stories} | Selected: {state.selected_name} ({state.selected_category})" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{state.filter}",
                    placeholder: "Filter stories by name or category...",
                    oninput: move |event| {
                        let _ = send_ui_event(&FilterStoriesEvent { query: event.value() });
                    },
                }
            }
            div { class: "grid grid-cols-[240px_1fr] gap-4",
                ul { class: "flex flex-col gap-1.5 max-h-[420px] overflow-auto pr-1",
                    for story in state.stories.iter() {
                        li { key: "{story.index}",
                            button {
                                class: if story.selected {
                                    "w-full text-left px-3 py-2 rounded-lg border border-blue-500 bg-blue-950 text-sm text-zinc-100 cursor-pointer"
                                } else {
                                    "w-full text-left px-3 py-2 rounded-lg border border-zinc-800 bg-zinc-900 hover:bg-zinc-800 text-sm text-zinc-200 cursor-pointer"
                                },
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
                pre { class: "m-0 rounded-lg border border-zinc-800 bg-zinc-900 p-3 font-mono text-xs text-zinc-200 whitespace-pre-wrap max-h-[420px] overflow-auto", "{state.metadata_ron}" }
            }
        }
    }
}

fn on_filter(trigger: On<UiEvent<FilterStoriesEvent>>, mut state: ResMut<GalleryDemoState>) {
    state.filter = trigger.event().query.clone();
}

fn on_select(trigger: On<UiEvent<SelectStoryEvent>>, mut state: ResMut<GalleryDemoState>) {
    if trigger.event().index < Story::ALL.len() {
        state.selected = trigger.event().index;
    }
}

fn publish_gallery(
    state: Res<GalleryDemoState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<GalleryDemoUiState>,
) {
    let needle = state.filter.trim().to_ascii_lowercase();
    let stories: Vec<StoryRowView> = Story::ALL
        .iter()
        .enumerate()
        .filter(|(_, story)| {
            let def = StoryDefinition::from(**story);
            needle.is_empty()
                || def.title.to_ascii_lowercase().contains(&needle)
                || def.category.to_ascii_lowercase().contains(&needle)
        })
        .map(|(index, story)| {
            let def = StoryDefinition::from(*story);
            StoryRowView {
                index,
                name: def.title,
                category: def.category,
                selected: index == state.selected,
            }
        })
        .collect();
    let current = Story::ALL[state.selected.min(Story::ALL.len().saturating_sub(1))];
    let current_def = StoryDefinition::from(current);

    writer.sync_all(
        pages,
        &GalleryDemoUiState {
            filter: state.filter.clone(),
            total_stories: Story::ALL.len(),
            stories,
            selected_name: current_def.title,
            selected_category: current_def.category,
            metadata_ron: <&str>::from(current).to_string(),
        },
    );
}

#[contract(Default, Eq)]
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
