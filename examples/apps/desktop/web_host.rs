use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::{EffectiveStartupUrl, UiIpcSet};
use vmux_app::manifest::hosting::{Contract, HostedApplication, HostingPlugin, Package};
use vmux_app::manifest::{CompositionPlugin, FeatureManifestOwner, ManifestPlugin};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Host a manifest-validated web application alongside a native ping feature.
    let mut config = DesktopConfig {
        title: ("Vmux Web Host").into(),
        width: 960,
        height: 640,
        startup_page: Some(&WEB_HOST_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    let package = Package::try_from(PACKAGE).expect("valid package");
    let mut contract = Contract::from(SDK_REVISION);
    contract.events.push(PingRequest::PERMISSION.into());

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            CompositionPlugin::default(),
            NativePingPlugin,
            HostingPlugin::new(contract, package),
        ))
        .run();
}

static WEB_HOST_PAGE: Page = Page {
    url: "app://web-host/",
    component: WebHostPageView,
    title: "Hosted Web App",
    permissions: &[WebHostUiState::PERMISSION, PingRequest::PERMISSION],
    ..Page::DEFAULT
};

// Provides the native `native.ping` capability consumed by the hosted package.
struct NativePingPlugin;

impl Plugin for NativePingPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<FeatureManifestOwner<NativePing>, PingTotal>()
            .add_plugins((
                ManifestPlugin::<NativePing>::from_source(NativePing::SOURCE),
                UiPlugin::<WebHostUiState, PingRequest>::default(),
            ))
            .add_message::<PingRequest>()
            .add_observer(forward_ui_ping)
            .add_systems(
                Update,
                (handle_ping, publish_state)
                    .chain()
                    .after(UiIpcSet::Dispatch),
            );
    }
}

#[component]
fn WebHostPageView() -> Element {
    let binding = use_ui_state::<WebHostUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Web Host" }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-1 text-sm",
                p { class: "text-zinc-400", "Hosted entry: ", span { class: "text-zinc-100 font-mono", "{state.entry_url}" } }
                p { class: "text-zinc-400", "Ping total: ", strong { class: "text-zinc-100", "{state.total}" } }
            }
            button {
                class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                onclick: move |_| {
                    let _ = send_ui_event(&PingRequest { count: 1 });
                },
                "Send Ping"
            }
        }
    }
}

// Bridges UI IPC events into ECS domain messages.
fn forward_ui_ping(trigger: On<UiEvent<PingRequest>>, mut requests: MessageWriter<PingRequest>) {
    requests.write(PingRequest {
        count: trigger.event().count,
    });
}

fn handle_ping(
    mut requests: MessageReader<PingRequest>,
    mut totals: Query<&mut PingTotal, With<FeatureManifestOwner<NativePing>>>,
) {
    for request in requests.read() {
        for mut total in &mut totals {
            total.0 += request.count;
        }
    }
}

// Pushes updated totals and resolved startup URL to ready hosted pages.
fn publish_state(
    totals: Query<&PingTotal, With<FeatureManifestOwner<NativePing>>>,
    changed_totals: Query<(), (With<FeatureManifestOwner<NativePing>>, Changed<PingTotal>)>,
    urls: Query<&EffectiveStartupUrl, With<HostedApplication>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    new_pages: Query<(), (With<HostedPage>, Added<UiIpcReady>)>,
    mut writer: UiStateWriter<WebHostUiState>,
) {
    if changed_totals.is_empty() && new_pages.is_empty() {
        return;
    }
    let total = totals.iter().next().map(|t| t.0).unwrap_or(0);
    let entry_url = urls
        .iter()
        .next()
        .map(|u| u.0.clone())
        .unwrap_or_else(|| "https://example.test/app/".to_string());
    for page in &pages {
        writer.push(
            page,
            WebHostUiState {
                entry_url: entry_url.clone(),
                total,
            },
        );
    }
}

#[ui_state(Default, Eq)]
struct WebHostUiState {
    entry_url: String,
    total: u32,
}

#[ui_event]
#[derive(Message)]
struct PingRequest {
    count: u32,
}

#[derive(Component, Default)]
struct PingTotal(u32);

struct NativePing;

impl NativePing {
    const SOURCE: &'static str =
        r#"(metadata: Some((id: "native.ping", version: "1.0.0", provides: ["native.ping"])))"#;
}

const SDK_REVISION: &str = "1111111111111111111111111111111111111111";

const PACKAGE: &str = r#"(
    schema_version: 1,
    sdk_revision: "1111111111111111111111111111111111111111",
    entry: "https://example.test/app/",
    manifest: (
        metadata: Some((
            id: "example.desktop_web_host",
            version: "1.0.0",
            dependencies: [(id: "native.ping", version: "^1.0")],
            capabilities: ["native.ping"],
            targets: ["headless"],
        )),
        pages: [(
            url: "https://example.test/app/",
            title: "Hosted Web App",
            startup: true,
            permissions: ["PageReady", "PingRequest"],
        )],
    ),
)"#;
