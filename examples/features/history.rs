use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::PageMetadata;
use vmux_app::history::{HistoryCorePlugin, LastVisitedAt, RecordVisitRequest, Url, VisitCount};
use vmux_app::prelude::*;

#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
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

struct HistoryDemoPlugin;

impl Plugin for HistoryDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStatePlugin::<HistoryDemoUiState>::default(),
            UiIpcEventPlugin::<RecordVisitEvent>::default(),
            UiIpcEventPlugin::<FilterHistoryEvent>::default(),
        ))
        .init_resource::<HistoryFilter>()
        .add_systems(Startup, seed_visits)
        .add_observer(handle_record_visit)
        .add_observer(handle_filter)
        .add_systems(Update, publish_history);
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
    trigger: On<UiIpcInput<RecordVisitEvent>>,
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

fn handle_filter(trigger: On<UiIpcInput<FilterHistoryEvent>>, mut filter: ResMut<HistoryFilter>) {
    filter.0 = trigger.event().query.clone();
}

type ChangedUrls<'w, 's> = Query<
    'w,
    's,
    (),
    (
        With<Url>,
        Or<(Added<Url>, Changed<VisitCount>, Changed<LastVisitedAt>)>,
    ),
>;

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

fn publish_history(
    urls: Query<(&PageMetadata, &VisitCount, &LastVisitedAt), With<Url>>,
    changed_urls: ChangedUrls,
    filter: Res<HistoryFilter>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<HistoryDemoUiState>,
) {
    if changed_urls.is_empty() && !filter.is_changed() && updated_pages.is_empty() {
        return;
    }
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
    for page in &pages {
        writer.push(
            page,
            HistoryDemoUiState {
                filter: filter.0.clone(),
                entries: entries.clone(),
            },
        );
    }
}

#[component]
fn HistoryPageView() -> Element {
    let binding = use_ui_state::<HistoryDemoUiState>();
    let state = binding.state.read().clone();
    let mut url_draft = use_signal(String::new);
    let mut title_draft = use_signal(String::new);
    rsx! {
        div { class: "root",
            h1 { "Vmux History (vmux_history)" }
            div { class: "row",
                input {
                    value: "{url_draft}",
                    placeholder: "https://example.com",
                    oninput: move |event| url_draft.set(event.value()),
                }
                input {
                    value: "{title_draft}",
                    placeholder: "Page title",
                    oninput: move |event| title_draft.set(event.value()),
                }
                button {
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
                class: "search",
                value: "{state.filter}",
                placeholder: "Filter history by URL or title...",
                oninput: move |event| {
                    let _ = send_ui_event(&FilterHistoryEvent { query: event.value() });
                },
            }
            ul {
                for row in state.entries {
                    li {
                        div {
                            strong { "{row.title}" }
                            div { class: "url", "{row.url}" }
                        }
                        span { class: "badge", "{row.visits}x" }
                    }
                }
            }
        }
    }
}

static HISTORY_PAGE: Page = Page {
    permissions: &[
        HistoryDemoUiState::PERMISSION,
        RecordVisitEvent::PERMISSION,
        FilterHistoryEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-history/", HistoryPageView).titled("History")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;margin:12px 0}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}.search{width:100%;box-sizing:border-box;margin-bottom:12px}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}ul{list-style:none;padding:0}li{display:flex;justify-content:space-between;align-items:center;padding:8px 0;border-bottom:1px solid #1f2937}.url{color:#94a3b8;font-size:12px}.badge{padding:2px 8px;border-radius:999px;background:#1e293b;color:#93c5fd;font-size:12px}";

fn main() {
    let mut config = WindowHostConfig::new("Vmux History")
        .size(760, 520)
        .page(&HISTORY_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            HistoryCorePlugin,
            HistoryDemoPlugin,
        ))
        .run();
}
