use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::PageMetadata;
use vmux_app::history::{HistoryCorePlugin, LastVisitedAt, RecordVisitRequest, Url, VisitCount};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a browsing history demo backed by HistoryCorePlugin.
    let mut config = DesktopConfig {
        title: ("Vmux History").into(),
        width: 760,
        height: 520,
        startup_page: Some(&HISTORY_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            HistoryCorePlugin,
            HistoryDemoPlugin,
        ))
        .run();
}

static HISTORY_PAGE: Page = Page {
    url: "app://feature-history/",
    component: HistoryPageView,
    title: "History",
    permissions: &[
        HistoryDemoUiState::PERMISSION,
        RecordVisitEvent::PERMISSION,
        FilterHistoryEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Seeds sample visits and binds UI record/filter events to HistoryCorePlugin.
struct HistoryDemoPlugin;

impl Plugin for HistoryDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            HistoryDemoUiState,
            (RecordVisitEvent, FilterHistoryEvent),
        >::default())
            .init_resource::<HistoryFilter>()
            .add_systems(Startup, seed_visits)
            .add_observer(handle_record_visit)
            .add_observer(handle_filter)
            .add_systems(Update, publish_history);
    }
}

#[component]
fn HistoryPageView() -> Element {
    let binding = use_ui_state::<HistoryDemoUiState>();
    let state = binding.state.read().clone();
    let mut url_draft = use_signal(String::new);
    let mut title_draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux History (vmux_history)" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{url_draft}",
                    placeholder: "https://example.com",
                    oninput: move |event| url_draft.set(event.value()),
                }
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{title_draft}",
                    placeholder: "Page title",
                    oninput: move |event| title_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let url = url_draft();
                        if !url.trim().is_empty() {
                            let _ = send_ui_event(&RecordVisitEvent {
                                url,
                                title: title_draft(),
                            });
                            url_draft.set(String::new());
                            title_draft.set(String::new());
                        }
                    },
                    "Record Visit"
                }
            }
            input {
                class: "w-full rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                value: "{state.filter}",
                placeholder: "Filter history by URL or title...",
                oninput: move |event| {
                    let _ = send_ui_event(&FilterHistoryEvent { query: event.value() });
                },
            }
            ul { class: "divide-y divide-zinc-800",
                for row in state.entries {
                    li { class: "flex items-center justify-between py-2.5",
                        div {
                            strong { class: "text-sm font-medium text-zinc-100", "{row.title}" }
                            div { class: "text-xs text-zinc-400", "{row.url}" }
                        }
                        span { class: "rounded-full bg-zinc-800 px-2.5 py-0.5 text-xs font-medium text-blue-300", "{row.visits}x" }
                    }
                }
            }
        }
    }
}

fn seed_visits(mut requests: MessageWriter<RecordVisitRequest>) {
    requests.write(RecordVisitRequest {
        url: String::from("https://vmux.ai/docs/framework"),
        title: String::from("Vmux Framework Guide"),
    });
    requests.write(RecordVisitRequest {
        url: String::from("https://bevyengine.org"),
        title: String::from("Bevy Engine"),
    });
}

fn handle_record_visit(
    trigger: On<UiEvent<RecordVisitEvent>>,
    mut requests: MessageWriter<RecordVisitRequest>,
) {
    let event = trigger.event();
    let url = event.url.trim();
    if url.is_empty() {
        return;
    }
    let title = if event.title.trim().is_empty() {
        url.to_string()
    } else {
        event.title.trim().to_string()
    };
    requests.write(RecordVisitRequest {
        url: url.to_string(),
        title,
    });
}

fn handle_filter(trigger: On<UiEvent<FilterHistoryEvent>>, mut filter: ResMut<HistoryFilter>) {
    filter.0 = trigger.event().query.clone();
}

fn publish_history(
    urls: Query<(&PageMetadata, &VisitCount, &LastVisitedAt), With<Url>>,
    filter: Res<HistoryFilter>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<HistoryDemoUiState>,
) {
    let needle = filter.0.trim().to_lowercase();
    let mut entries: Vec<HistoryRow> = urls
        .iter()
        .filter(|(meta, _, _)| {
            needle.is_empty()
                || meta.url.to_lowercase().contains(&needle)
                || meta.title.to_lowercase().contains(&needle)
        })
        .map(|(meta, count, last)| HistoryRow {
            url: meta.url.clone(),
            title: meta.title.clone(),
            visits: count.0,
            last_visited_ms: last.0,
        })
        .collect();
    entries.sort_by(|left, right| {
        right
            .last_visited_ms
            .cmp(&left.last_visited_ms)
            .then_with(|| left.url.cmp(&right.url))
    });
    writer.sync_all(
        pages,
        &HistoryDemoUiState {
            filter: filter.0.clone(),
            entries,
        },
    );
}

#[contract(Default, Eq)]
struct HistoryRow {
    url: String,
    title: String,
    visits: u32,
    last_visited_ms: i64,
}

#[ui_state(Default, Eq)]
struct HistoryDemoUiState {
    filter: String,
    entries: Vec<HistoryRow>,
}

#[ui_event(Eq)]
struct RecordVisitEvent {
    url: String,
    title: String,
}

#[ui_event(Eq)]
struct FilterHistoryEvent {
    query: String,
}

#[derive(Resource, Default)]
struct HistoryFilter(String);
