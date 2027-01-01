use dioxus::prelude::{component, *};
use vmux_sdk::prelude::*;

fn main() {
    let mut window = WindowPlugins::new("ECS Primitive: vmux_query", &QUERY_PAGE)
        .size(760, 520)
        .stylesheet(vmux_examples::STYLESHEET);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        window = window.headless();
    }
    App::new()
        .add_plugins((
            window,
            QueryPlugin::for_query(CrateInfoQuery, |key: String| {
                Ok::<_, String>(format!("{key} — MIT OR Apache-2.0 (loaded via vmux_query)"))
            })
            .with_tags(|key| vec!["crates".into(), format!("crate:{key}")]),
            QueryExamplePlugin,
        ))
        .run();
}

static QUERY_PAGE: Page = Page {
    url: "app://primitive-query/",
    component: QueryDemoView,
    title: "vmux_query SWR Cache",
    permissions: vmux_page::ContractBinding::<
        QueryDemoUiState,
        (QuerySelectKeyEvent, QueryRefreshEvent),
    >::PERMISSIONS,
    contract: vmux_page::ContractBinding::<
        QueryDemoUiState,
        (QuerySelectKeyEvent, QueryRefreshEvent),
    >::INSTALL,
    ..Page::DEFAULT
};

struct CrateInfoQuery;

struct QueryExamplePlugin;

impl Plugin for QueryExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            QueryDemoUiState,
            (QuerySelectKeyEvent, QueryRefreshEvent),
        >::default())
            .add_systems(Startup, seed_subscription)
            .add_observer(on_select_key)
            .add_observer(on_refresh)
            .add_systems(
                PostUpdate,
                publish_state
                    .in_set(FrameSet::Project)
                    .before(UiStateFlushSet),
            );
    }
}

fn seed_subscription(mut commands: Commands) {
    commands.spawn(QuerySubscription::<CrateInfoQuery, _>::from(
        "vmux_query".to_string(),
    ));
}

fn on_select_key(
    trigger: On<UiEvent<QuerySelectKeyEvent>>,
    mut subs: Query<&mut QuerySubscription<CrateInfoQuery, String>>,
) {
    for mut sub in &mut subs {
        sub.key = trigger.event().payload.key.clone();
    }
}

fn on_refresh(
    _trigger: On<UiEvent<QueryRefreshEvent>>,
    mut client: QueryClient<CrateInfoQuery, String, String>,
    subs: Query<&QuerySubscription<CrateInfoQuery, String>>,
) {
    for sub in &subs {
        client.force_fetch(sub.key.clone());
    }
}

fn publish_state(
    subs: Query<&QuerySubscription<CrateInfoQuery, String>>,
    client: QueryClient<CrateInfoQuery, String, String>,
    pages: Query<Entity, With<HostedPage>>,
    mut writer: UiStateWriter<QueryDemoUiState>,
) {
    let Some(active_key) = subs.iter().next().map(|s| s.key.clone()) else {
        return;
    };
    let (phase, value, revision) = client
        .snapshot(&active_key)
        .map(|(p, s)| {
            (
                format!("{p:?}"),
                s.data.clone().unwrap_or_default(),
                s.revision,
            )
        })
        .unwrap_or_else(|| ("Idle".into(), String::new(), 0));
    let snapshot = QueryDemoUiState {
        active_key,
        phase,
        value,
        revision,
    };
    for page in &pages {
        writer.push(page, snapshot.clone());
    }
}

#[component]
fn QueryDemoView() -> Element {
    let state = use_ui_state::<QueryDemoUiState>().state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 p-6 font-sans text-zinc-100 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "vmux_query + QuerySubscription" }
            div { class: "flex gap-2",
                for key in ["vmux_query", "vmux_ecs", "vmux_ui"] {
                    button {
                        key: "{key}",
                        class: "rounded-md bg-zinc-800 px-3 py-1.5 text-xs hover:bg-zinc-700",
                        onclick: move |_| {
                            let _ = send_ui_event(&QuerySelectKeyEvent { key: key.into() });
                        },
                        "{key}"
                    }
                }
                button {
                    class: "rounded-md bg-blue-600 px-3 py-1.5 text-xs hover:bg-blue-500",
                    onclick: move |_| {
                        let _ = send_ui_event(&QueryRefreshEvent);
                    },
                    "Force Refetch"
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 text-xs space-y-1 font-mono",
                p { "Key: {state.active_key}" }
                p { "Phase: {state.phase} (rev {state.revision})" }
                p { "Data: {state.value}" }
            }
        }
    }
}

#[ui_state(Default, Eq)]
struct QueryDemoUiState {
    active_key: String,
    phase: String,
    value: String,
    revision: u64,
}

#[ui_event(Eq)]
struct QuerySelectKeyEvent {
    key: String,
}

#[ui_event(Eq)]
struct QueryRefreshEvent;
