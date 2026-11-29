use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::prelude::*;
use vmux_app::service::RemoteAuthorizationStore;
use vmux_app::service::pairing::{PairingInfo, Relay};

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

fn on_rotate_token(
    _trigger: On<UiIpcInput<RotateTokenEvent>>,
    mut state: ResMut<ServiceDemoState>,
) {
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

fn on_set_relay(trigger: On<UiIpcInput<SetRelayEvent>>, mut state: ResMut<ServiceDemoState>) {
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

fn publish_service(
    state: Res<ServiceDemoState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<ServiceDemoUiState>,
) {
    if !state.is_changed() && updated_pages.is_empty() {
        return;
    }
    for page in &pages {
        writer.push(
            page,
            ServiceDemoUiState {
                store_path: state.store_path.clone(),
                relay_url: state.relay.url().to_string(),
                pairing_token: state.pairing_token.clone(),
                pairing_uri: state.pairing_uri.clone(),
                authorized_count: state.authorized_count,
                status: state.status.clone(),
            },
        );
    }
}

#[component]
fn ServicePageView() -> Element {
    let binding = use_ui_state::<ServiceDemoUiState>();
    let state = binding.state.read().clone();
    let mut relay_draft = use_signal(|| String::from(Relay::DEFAULT_URL));
    rsx! {
        div { class: "root",
            h1 { "Vmux Service Pairing & Auth (vmux_service)" }
            p { class: "meta", "Auth store: {state.store_path}" }
            p { class: "meta", "Authorized devices: {state.authorized_count} | {state.status}" }
            div { class: "row",
                input {
                    value: "{relay_draft}",
                    placeholder: "Relay URL (https://relay.vmux.ai)",
                    oninput: move |event| relay_draft.set(event.value()),
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&SetRelayEvent { url: relay_draft() });
                    },
                    "Update Relay"
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&RotateTokenEvent);
                    },
                    "Rotate Token"
                }
            }
            h2 { "Pairing Token" }
            pre { class: "box", "{state.pairing_token}" }
            h2 { "Pairing Deep Link" }
            pre { class: "box", "{state.pairing_uri}" }
        }
    }
}

static SERVICE_PAGE: Page = Page {
    permissions: &[
        ServiceDemoUiState::PERMISSION,
        RotateTokenEvent::PERMISSION,
        SetRelayEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-service/", ServicePageView).titled("Service")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;margin:12px 0}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}.box{background:#181b22;border:1px solid #1f2937;border-radius:8px;padding:12px;font-family:monospace;word-break:break-all;white-space:pre-wrap}.meta{color:#94a3b8;font-size:13px}";

fn main() {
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

    let mut config = WindowHostConfig::new("Vmux Service Pairing & Auth")
        .size(800, 520)
        .page(&SERVICE_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .insert_resource(state)
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            ServiceDemoPlugin,
        ))
        .run();
}
