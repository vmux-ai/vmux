use std::sync::OnceLock;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::{EffectiveStartupUrl, UiIpcSet};
use vmux_app::manifest::hosting::{Contract, FeatureHostPlugin, HostedApplication, Package};
use vmux_app::manifest::{
    CompositionPlugin, FeatureManifest, FeatureManifestOwner, FeatureManifestSource, FeaturePlugin,
};
use vmux_app::prelude::*;

fn main() {
    // Host a manifest-validated web application alongside a native ping feature.
    let mut config = DesktopConfig::new("Vmux Web Host")
        .size(960, 640)
        .page(&WEB_HOST_PAGE)
        .stylesheet(vmux_examples::STYLESHEET);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }
    let package = Package::try_parse(PACKAGE).expect("valid package");
    let contract = Contract::new(SDK_REVISION).event::<PingRequest>();

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            CompositionPlugin::default(),
            NativePingPlugin,
            FeatureHostPlugin::new(contract, package),
        ))
        .run();
}

static WEB_HOST_PAGE: Page = Page::pane("app://web-host/", WebHostPageView)
    .titled("Hosted Web App")
    .with_permissions(&[WebHostUiState::PERMISSION, PingRequest::PERMISSION]);

// Provides the native `native.ping` capability consumed by the hosted package.
struct NativePingPlugin;

impl Plugin for NativePingPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<FeatureManifestOwner<NativePing>, PingTotal>()
            .add_plugins((
                FeaturePlugin::<NativePing>::default(),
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

impl FeatureManifestSource for NativePing {
    const SOURCE: &'static str =
        r#"(metadata: Some((id: "native.ping", version: "1.0.0", provides: ["native.ping"])))"#;

    fn cache() -> &'static OnceLock<FeatureManifest> {
        static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
        &CACHE
    }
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
