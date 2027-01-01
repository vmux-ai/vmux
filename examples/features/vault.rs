use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::prelude::*;
use vmux_app::vault::storage::{GeneratedRecoveryKey, Status, Storage};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Inspect a temporary vault layout, generate recovery keys, and check managed paths.
    let temp = tempfile::tempdir().unwrap();
    let storage = Storage {
        root: temp.path().join("config"),
        repository: temp.path().join("vault"),
    };
    let status = Status::from(&storage);
    let recovery_preview = GeneratedRecoveryKey::try_from(())
        .map(|key| zeroize::Zeroizing::<String>::from(&key).to_string())
        .unwrap_or_default();
    let sample = storage.root.join("settings.ron");
    let managed_check = format!("settings.ron -> exists={}", sample.exists());

    let mut config = DesktopConfig {
        title: ("Vmux Vault Studio").into(),
        width: 760,
        height: 480,
        startup_page: Some(&VAULT_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(VaultDemoState {
            _temp: temp,
            storage,
            status,
            managed_check,
            recovery_preview,
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            VaultDemoPlugin,
        ))
        .run();
}

static VAULT_PAGE: Page = Page {
    url: "app://feature-vault/",
    component: VaultPageView,
    title: "Vault",
    permissions: &[
        VaultDemoUiState::PERMISSION,
        GenerateRecoveryEvent::PERMISSION,
        CheckPathEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Handles recovery-key generation and managed-path queries for the Vault UI.
struct VaultDemoPlugin;

impl Plugin for VaultDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            VaultDemoUiState,
            (GenerateRecoveryEvent, CheckPathEvent),
        >::default())
            .add_observer(handle_generate_recovery)
            .add_observer(handle_check_path)
            .add_systems(Update, publish_vault);
    }
}

#[component]
fn VaultPageView() -> Element {
    let binding = use_ui_state::<VaultDemoUiState>();
    let state = binding.state.read().clone();
    let mut path_draft = use_signal(|| String::from("settings.ron"));
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Vault Studio (vmux_vault)" }
            div { class: "space-y-1 text-sm text-zinc-400",
                p { "Root: {state.root}" }
                p { "Initialized: {state.initialized} | Encrypted: {state.encrypted} | Unlocked: {state.unlocked}" }
            }
            div { class: "flex gap-2",
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&GenerateRecoveryEvent);
                    },
                    "Generate Recovery Key"
                }
            }
            pre { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-3 font-mono text-xs text-zinc-200 break-all whitespace-pre-wrap", "{state.recovery_preview}" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{path_draft}",
                    placeholder: "Relative path (e.g. settings.ron or .git/config)",
                    oninput: move |event| path_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&CheckPathEvent { relative: path_draft() });
                    },
                    "Check Managed Path"
                }
            }
            p { class: "text-sm font-mono text-zinc-300", "{state.managed_check}" }
        }
    }
}

fn handle_generate_recovery(
    _trigger: On<UiEvent<GenerateRecoveryEvent>>,
    mut state: ResMut<VaultDemoState>,
) {
    state.recovery_preview = match GeneratedRecoveryKey::try_from(()) {
        Ok(key) => zeroize::Zeroizing::<String>::from(&key).to_string(),
        Err(error) => format!("Error: {error}"),
    };
}

fn handle_check_path(trigger: On<UiEvent<CheckPathEvent>>, mut state: ResMut<VaultDemoState>) {
    let relative = trigger.event().relative.trim();
    if relative.is_empty() {
        return;
    }
    let full = state.storage.root.join(relative);
    state.managed_check = format!("{relative} -> exists={}", full.exists());
}

fn publish_vault(
    state: Res<VaultDemoState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<VaultDemoUiState>,
) {
    writer.sync_all(
        pages,
        &VaultDemoUiState {
            root: state.storage.root.display().to_string(),
            initialized: state.status.initialized,
            encrypted: state.status.encrypted,
            unlocked: state.status.unlocked,
            managed_check: state.managed_check.clone(),
            recovery_preview: state.recovery_preview.clone(),
        },
    );
}

#[ui_state(Default, Eq)]
struct VaultDemoUiState {
    root: String,
    initialized: bool,
    encrypted: bool,
    unlocked: bool,
    managed_check: String,
    recovery_preview: String,
}

#[ui_event(Eq)]
struct GenerateRecoveryEvent;

#[ui_event(Eq)]
struct CheckPathEvent {
    relative: String,
}

#[derive(Resource)]
struct VaultDemoState {
    _temp: tempfile::TempDir,
    storage: Storage,
    status: Status,
    managed_check: String,
    recovery_preview: String,
}
