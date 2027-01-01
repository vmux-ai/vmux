use std::time::Duration;

use bevy_ecs::prelude::*;
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_sdk::prelude::*;
use vmux_sdk::window::update::{
    CheckUpdatesRequest, UpdateConfig, UpdatePlugin, UpdatePolicy, UpdateSet, UpdateStatus,
};

fn main() {
    let mut config = DesktopConfig {
        title: ("SDK Primitive: UpdatePlugin").into(),
        width: 640,
        height: 440,
        startup_page: Some(&UPDATER_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    let update_config = UpdateConfig::new("0.1.0")
        .with_endpoint("stable", "https://example.invalid/updates/stable.json")
        .with_endpoint("preview", "https://example.invalid/updates/preview.json")
        .with_initial_delay(Duration::from_secs(3600));
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            UpdatePlugin::new(update_config),
            UpdaterExamplePlugin,
        ))
        .run();
}

static UPDATER_PAGE: Page = Page {
    url: "app://primitive-updater/",
    component: UpdaterView,
    title: "Auto-Updater",
    permissions: &[
        UpdaterDemoUiState::PERMISSION,
        SwitchChannelEvent::PERMISSION,
        TriggerCheckEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct UpdaterExamplePlugin;

impl Plugin for UpdaterExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            UpdaterDemoUiState,
            (SwitchChannelEvent, TriggerCheckEvent),
        >::default())
            .add_observer(on_switch_channel)
            .add_observer(on_trigger_check)
            .add_systems(Update, publish_state.after(UpdateSet::Schedule));
    }
}

#[component]
fn UpdaterView() -> Element {
    let binding = use_ui_state::<UpdaterDemoUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "vmux_os::update::UpdatePlugin" }
                p { class: "text-xs text-zinc-400",
                    "Manage release channels via UpdatePolicy and inspect UpdateStatus transitions driven by CheckUpdatesRequest."
                }
            }
            div { class: "flex flex-wrap gap-2",
                for channel in ["stable", "preview"] {
                    button {
                        class: if state.channel == channel {
                            "rounded-md bg-zinc-100 px-3 py-1.5 text-xs font-medium text-zinc-950 cursor-pointer"
                        } else {
                            "rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-300 cursor-pointer"
                        },
                        onclick: move |_| {
                            let _ = send_ui_event(&SwitchChannelEvent {
                                channel: channel.to_string(),
                            });
                        },
                        "{channel}"
                    }
                }
                button {
                    class: "ml-auto rounded-md bg-blue-600 hover:bg-blue-500 px-4 py-1.5 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&TriggerCheckEvent {});
                    },
                    "Check for updates"
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2 text-xs font-mono",
                div { class: "flex justify-between",
                    span { class: "text-zinc-500", "channel" }
                    span { class: "text-zinc-100", "{state.channel}" }
                }
                div { class: "flex justify-between",
                    span { class: "text-zinc-500", "phase" }
                    span { class: "text-zinc-100", "{state.phase}" }
                }
                if !state.detail.is_empty() {
                    div { class: "pt-2 border-t border-zinc-800 text-zinc-400", "{state.detail}" }
                }
            }
        }
    }
}

fn on_switch_channel(
    trigger: On<UiEvent<SwitchChannelEvent>>,
    mut policy: Query<&mut UpdatePolicy>,
) {
    if let Ok(mut policy) = policy.single_mut() {
        policy.active_channel = trigger.event().channel.clone();
    }
}

fn on_trigger_check(
    _trigger: On<UiEvent<TriggerCheckEvent>>,
    policy: Query<&UpdatePolicy>,
    mut requests: MessageWriter<CheckUpdatesRequest>,
) {
    let Ok(policy) = policy.single() else {
        return;
    };
    requests.write(CheckUpdatesRequest {
        force: true,
        channel: Some(policy.active_channel.clone()),
    });
}

fn publish_state(
    policy: Query<&UpdatePolicy>,
    status: Query<&UpdateStatus>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<UpdaterDemoUiState>,
) {
    let (Ok(policy), Ok(status)) = (policy.single(), status.single()) else {
        return;
    };
    let phase = format!("{:?}", status.phase);
    let detail = status
        .error
        .clone()
        .or_else(|| status.version.clone())
        .unwrap_or_default();
    writer.sync_all(
        pages,
        &UpdaterDemoUiState {
            channel: policy.active_channel.clone(),
            phase,
            detail,
        },
    );
}

#[ui_state(Default, Eq)]
struct UpdaterDemoUiState {
    channel: String,
    phase: String,
    detail: String,
}

#[ui_event(Eq)]
struct SwitchChannelEvent {
    channel: String,
}

#[ui_event(Eq)]
struct TriggerCheckEvent {}
