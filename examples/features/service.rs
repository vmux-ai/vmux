use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::prelude::*;
use vmux_app::service::RemoteAuthorizationStore;
use vmux_app::service::pairing::{PairingInfo, Relay};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Initialize a temporary authorization store and preview pairing tokens and deep links.
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("authorized_devices.json");
    let store = RemoteAuthorizationStore::new(path.clone());
    store.ensure().unwrap();
    let mut state = ServiceDemoState {
        _temp: temp,
        store,
        store_path: path.display().to_string(),
        relay: Relay::resolve(None),
        pairing_token: String::new(),
        pairing_uri: String::new(),
        authorized_count: 0,
        status: String::from("Initialized temp authorization store"),
    };
    if let Err(error) = state.refresh() {
        state.status = error;
    }

    let mut config = DesktopConfig {
        title: ("Vmux Service Pairing & Auth").into(),
        width: 800,
        height: 520,
        startup_page: Some(&SERVICE_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(state)
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            ServiceDemoPlugin,
        ))
        .run();
}

static SERVICE_PAGE: Page = Page {
    url: "app://feature-service/",
    component: ServicePageView,
    title: "Service",
    permissions: &[
        ServiceDemoUiState::PERMISSION,
        RotateTokenEvent::PERMISSION,
        SetRelayEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Handles relay URL updates and pairing token rotation against RemoteAuthorizationStore.
struct ServiceDemoPlugin;

impl Plugin for ServiceDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            ServiceDemoUiState,
            (RotateTokenEvent, SetRelayEvent),
        >::default())
            .add_observer(on_rotate_token)
            .add_observer(on_set_relay)
            .add_systems(Update, publish_service);
    }
}

#[component]
fn ServicePageView() -> Element {
    let binding = use_ui_state::<ServiceDemoUiState>();
    let state = binding.state.read().clone();
    let mut relay_draft = use_signal(|| String::from(Relay::DEFAULT_URL));
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Service Pairing & Auth (vmux_service)" }
            div { class: "space-y-1 text-sm text-zinc-400",
                p { "Auth store: {state.store_path}" }
                p { "Authorized devices: {state.authorized_count} | {state.status}" }
            }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{relay_draft}",
                    placeholder: "Relay URL (https://relay.vmux.ai)",
                    oninput: move |event| relay_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SetRelayEvent { url: relay_draft() });
                    },
                    "Update Relay"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-4 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&RotateTokenEvent);
                    },
                    "Rotate Token"
                }
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Pairing Token" }
            pre { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-3 font-mono text-xs text-zinc-200 whitespace-pre-wrap break-all", "{state.pairing_token}" }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Pairing Deep Link" }
            pre { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-3 font-mono text-xs text-zinc-200 whitespace-pre-wrap break-all", "{state.pairing_uri}" }
        }
    }
}

fn on_rotate_token(_trigger: On<UiEvent<RotateTokenEvent>>, mut state: ResMut<ServiceDemoState>) {
    match state.store.reset() {
        Ok(()) => match state.refresh() {
            Ok(()) => {
                state.status = String::from("Rotated pairing token and reset authorizations");
            }
            Err(error) => {
                state.status = error;
            }
        },
        Err(error) => {
            state.status = format!("Reset failed: {error}");
        }
    }
}

fn on_set_relay(trigger: On<UiEvent<SetRelayEvent>>, mut state: ResMut<ServiceDemoState>) {
    let raw = trigger.event().url.trim();
    if let Some(relay) = Relay::normalized(raw) {
        let previous = state.relay.clone();
        state.relay = relay;
        match state.refresh() {
            Ok(()) => {
                state.status = format!("Updated relay URL to {}", state.relay.url());
            }
            Err(error) => {
                state.relay = previous;
                state.status = error;
            }
        }
    } else {
        state.status = String::from("Relay URL cannot be empty");
    }
}

fn publish_service(
    state: Res<ServiceDemoState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<ServiceDemoUiState>,
) {
    writer.sync_all(
        pages,
        &ServiceDemoUiState {
            store_path: state.store_path.clone(),
            relay_url: state.relay.url().to_string(),
            pairing_token: state.pairing_token.clone(),
            pairing_uri: state.pairing_uri.clone(),
            authorized_count: state.authorized_count,
            status: state.status.clone(),
        },
    );
}

#[ui_state(Default, Eq)]
struct ServiceDemoUiState {
    store_path: String,
    relay_url: String,
    pairing_token: String,
    pairing_uri: String,
    authorized_count: usize,
    status: String,
}

#[ui_event(Eq)]
struct RotateTokenEvent;

#[ui_event(Eq)]
struct SetRelayEvent {
    url: String,
}

#[derive(Resource)]
struct ServiceDemoState {
    _temp: tempfile::TempDir,
    store: RemoteAuthorizationStore,
    store_path: String,
    relay: Relay,
    pairing_token: String,
    pairing_uri: String,
    authorized_count: usize,
    status: String,
}

impl ServiceDemoState {
    fn refresh(&mut self) -> std::result::Result<(), String> {
        let token = self
            .store
            .pairing_token()
            .map_err(|error| format!("Failed to read pairing token: {error}"))?;
        let authorized_count = self
            .store
            .devices()
            .map_err(|error| format!("Failed to read authorized devices: {error}"))?
            .len();
        let pairing_uri = PairingInfo::new(
            self.relay.url(),
            "demo-relay-token",
            &token,
            "sha256:demo-fingerprint",
            "demo-workstation",
        )
        .map_err(|error| format!("Invalid relay URL: {error}"))?
        .deep_link;
        self.pairing_token = token;
        self.pairing_uri = pairing_uri;
        self.authorized_count = authorized_count;
        Ok(())
    }
}
