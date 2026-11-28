use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::prelude::*;
use vmux_app::vault::storage::{GeneratedRecoveryKey, VaultStatus, VaultStorage};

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
    storage: VaultStorage,
    status: VaultStatus,
    managed_check: String,
    recovery_preview: String,
}

struct VaultDemoPlugin;

impl Plugin for VaultDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStatePlugin::<VaultDemoUiState>::default(),
            UiIpcEventPlugin::<GenerateRecoveryEvent>::default(),
            UiIpcEventPlugin::<CheckPathEvent>::default(),
        ))
        .add_observer(handle_generate_recovery)
        .add_observer(handle_check_path)
        .add_systems(Update, publish_vault);
    }
}

fn handle_generate_recovery(
    _trigger: On<UiIpcInput<GenerateRecoveryEvent>>,
    mut state: ResMut<VaultDemoState>,
) {
    state.recovery_preview = match GeneratedRecoveryKey::generate() {
        Ok(key) => key.display().to_string(),
        Err(error) => format!("Error: {error}"),
    };
}

fn handle_check_path(trigger: On<UiIpcInput<CheckPathEvent>>, mut state: ResMut<VaultDemoState>) {
    let relative = trigger.event().relative.trim();
    if relative.is_empty() {
        return;
    }
    let full = state.storage.root().join(relative);
    let managed = state.storage.manages(&full);
    state.managed_check = format!("{relative} -> managed={managed}");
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

fn publish_vault(
    state: Res<VaultDemoState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<VaultDemoUiState>,
) {
    if !state.is_changed() && updated_pages.is_empty() {
        return;
    }
    for page in &pages {
        writer.push(
            page,
            VaultDemoUiState {
                root: state.storage.root().display().to_string(),
                initialized: state.status.initialized,
                encrypted: state.status.encrypted,
                unlocked: state.status.unlocked,
                managed_check: state.managed_check.clone(),
                recovery_preview: state.recovery_preview.clone(),
            },
        );
    }
}

#[component]
fn VaultPageView() -> Element {
    let binding = use_ui_state::<VaultDemoUiState>();
    let state = binding.state.read().clone();
    let mut path_draft = use_signal(|| String::from("settings.ron"));
    rsx! {
        div { class: "root",
            h1 { "Vmux Vault Studio (vmux_vault)" }
            p { class: "meta", "Root: {state.root}" }
            p { class: "meta", "Initialized: {state.initialized} | Encrypted: {state.encrypted} | Unlocked: {state.unlocked}" }
            div { class: "row",
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&GenerateRecoveryEvent);
                    },
                    "Generate Recovery Key"
                }
            }
            pre { class: "key", "{state.recovery_preview}" }
            div { class: "row",
                input {
                    value: "{path_draft}",
                    placeholder: "Relative path (e.g. settings.ron or .git/config)",
                    oninput: move |event| path_draft.set(event.value()),
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&CheckPathEvent { relative: path_draft() });
                    },
                    "Check Managed Path"
                }
            }
            p { "{state.managed_check}" }
        }
    }
}

static VAULT_PAGE: Page = Page {
    permissions: &[
        VaultDemoUiState::PERMISSION,
        GenerateRecoveryEvent::PERMISSION,
        CheckPathEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-vault/", VaultPageView).titled("Vault")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;margin:12px 0}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}.key{background:#181b22;border:1px solid #1f2937;border-radius:8px;padding:12px;font-family:monospace;word-break:break-all}.meta{color:#94a3b8}";

fn main() {
    let temp = tempfile::tempdir().unwrap();
    let storage = VaultStorage::at(temp.path().join("config"), temp.path().join("vault"));
    let status = VaultStatus::inspect(&storage);
    let recovery_preview = GeneratedRecoveryKey::generate()
        .map(|key| key.display().to_string())
        .unwrap_or_default();
    let sample = storage.root().join("settings.ron");
    let managed_check = format!("settings.ron -> managed={}", storage.manages(&sample));

    let mut config = WindowHostConfig::new("Vmux Vault Studio")
        .size(760, 480)
        .page(&VAULT_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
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
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            VaultDemoPlugin,
        ))
        .run();
}
