use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::api::remote::Live;
use vmux_app::prelude::*;
use vmux_app::remote::RemotePlugin;
use vmux_flag::flag::{Configuration, Context, Decision, Source, Value};
use vmux_flag::{
    DevelopmentOverride, Generation, InstallationScope, OverridePolicy, ProviderBundle, Receive,
    ReleaseProvider, RuntimePlugin, Tick,
};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a live feature-flag evaluator for `remote.live` cloud snapshots and dev overrides.
    let mut config = DesktopConfig {
        title: ("Vmux Remote Admission").into(),
        width: 760,
        height: 440,
        startup_page: Some(&REMOTE_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            RemoteDemoPlugin,
        ))
        .run();
}

static REMOTE_PAGE: Page = Page {
    url: "app://feature-remote/",
    component: RemotePageView,
    title: "Remote",
    permissions: &[
        RemoteDemoUiState::PERMISSION,
        PushCloudFlagEvent::PERMISSION,
        SetDevOverrideEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct RemoteDemoPlugin;

impl Plugin for RemoteDemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(RemoteDemoState {
            provider: None,
            revision: 0,
            dev_override: String::from("none"),
            status: String::from("Booting remote.live feature flag evaluation"),
        })
        .init_resource::<PendingSnapshot>()
        .add_plugins((
            RuntimePlugin,
            RemotePlugin { host: false },
            UiPlugin::<RemoteDemoUiState, (PushCloudFlagEvent, SetDevOverrideEvent)>::default(),
        ))
        .add_systems(Startup, seed_provider)
        .add_observer(on_push_cloud_flag)
        .add_observer(on_set_dev_override)
        .add_systems(Update, (flush_snapshot, publish_remote).chain());
        let world = app.world_mut();
        if let Ok(mut policy) = world.query::<&mut OverridePolicy>().single_mut(world) {
            *policy = OverridePolicy::DEVELOPMENT;
        }
    }
}

#[component]
fn RemotePageView() -> Element {
    let binding = use_ui_state::<RemoteDemoUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Remote Admission (vmux_remote)" }
            p { class: "text-sm text-zinc-400", "{state.status}" }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-1.5",
                p { class: "text-sm", "remote.live decision: ", strong { class: "text-zinc-50", "{state.live_enabled}" } }
                p { class: "text-xs text-zinc-400", "Source: {state.source} | Cloud rev: {state.revision} | Retained rev: {state.retained_revision} | Override: {state.dev_override}" }
            }
            div { class: "flex flex-wrap gap-2",
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&PushCloudFlagEvent { enabled: true });
                    },
                    "Cloud: Enable remote.live"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&PushCloudFlagEvent { enabled: false });
                    },
                    "Cloud: Kill-switch OFF"
                }
            }
            div { class: "flex flex-wrap gap-2",
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SetDevOverrideEvent { mode: String::from("on") });
                    },
                    "Dev Override: ON"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SetDevOverrideEvent { mode: String::from("off") });
                    },
                    "Dev Override: OFF"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SetDevOverrideEvent { mode: String::from("none") });
                    },
                    "Clear Override"
                }
            }
        }
    }
}

fn seed_provider(
    mut state: ResMut<RemoteDemoState>,
    mut ticks: MessageWriter<Tick>,
    mut commands: Commands,
) {
    let provider = commands
        .spawn((ProviderBundle::from("production"), ReleaseProvider))
        .id();
    commands.spawn((
        Name::new("Installation"),
        InstallationScope,
        Context::from("demo-host"),
    ));
    state.provider = Some(provider);
    ticks.write(Tick(1000));
}

fn on_push_cloud_flag(
    trigger: On<UiEvent<PushCloudFlagEvent>>,
    mut pending: ResMut<PendingSnapshot>,
) {
    pending.0 = Some(trigger.event().enabled);
}

// Feeds a new cloud flag document into the feature-flag evaluation pipeline.
fn flush_snapshot(
    mut pending: ResMut<PendingSnapshot>,
    mut state: ResMut<RemoteDemoState>,
    generations: Query<&Generation>,
    mut receives: MessageWriter<Receive>,
) {
    let Some(enabled) = pending.0.take() else {
        return;
    };
    let Some(provider) = state.provider else {
        return;
    };
    let generation = generations.get(provider).map(|value| value.0).unwrap_or(0);
    state.revision += 1;
    let revision = state.revision;
    receives.write(Receive {
        receipt: None,
        provider,
        generation,
        source: Source::Cloud,
        document: vmux_flag::snapshot::Document {
            schema_version: 1,
            environment: "production".into(),
            revision,
            issued_at: 1000 + revision,
            valid_until: 2000 + revision,
            flags: BTreeMap::from([("remote.live".into(), Configuration::from(enabled))]),
        },
    });
    state.status = format!("Pushed cloud snapshot rev {revision}: remote.live = {enabled}");
}

fn on_set_dev_override(
    trigger: On<UiEvent<SetDevOverrideEvent>>,
    live_entities: Query<Entity, With<Live>>,
    mut state: ResMut<RemoteDemoState>,
    mut commands: Commands,
) {
    let Ok(live) = live_entities.single() else {
        return;
    };
    let mode = trigger.event().mode.as_str();
    match mode {
        "on" => {
            commands
                .entity(live)
                .insert(DevelopmentOverride(Value::Boolean(true)));
            state.dev_override = String::from("on");
            state.status = String::from("Applied DevelopmentOverride(true)");
        }
        "off" => {
            commands
                .entity(live)
                .insert(DevelopmentOverride(Value::Boolean(false)));
            state.dev_override = String::from("off");
            state.status = String::from("Applied DevelopmentOverride(false)");
        }
        _ => {
            commands.entity(live).remove::<DevelopmentOverride>();
            state.dev_override = String::from("none");
            state.status = String::from("Cleared DevelopmentOverride");
        }
    }
}

fn publish_remote(
    state: Res<RemoteDemoState>,
    decisions: Query<&Decision<bool>, With<Live>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<RemoteDemoUiState>,
) {
    let (live_enabled, source, retained_revision) = match decisions.single() {
        Ok(decision) => (
            decision.value,
            format!("{:?}", decision.details.source),
            decision
                .details
                .retained_revision
                .map(|rev| rev.to_string())
                .unwrap_or_else(|| String::from("none")),
        ),
        Err(_) => (false, String::from("Pending"), String::from("none")),
    };

    writer.sync_all(
        pages,
        &RemoteDemoUiState {
            live_enabled,
            source,
            revision: state.revision,
            retained_revision,
            dev_override: state.dev_override.clone(),
            status: state.status.clone(),
        },
    );
}

#[ui_state(Default, Eq)]
struct RemoteDemoUiState {
    live_enabled: bool,
    source: String,
    revision: u64,
    retained_revision: String,
    dev_override: String,
    status: String,
}

#[ui_event(Eq)]
struct PushCloudFlagEvent {
    enabled: bool,
}

#[ui_event(Eq)]
struct SetDevOverrideEvent {
    mode: String,
}

#[derive(Resource)]
struct RemoteDemoState {
    provider: Option<Entity>,
    revision: u64,
    dev_override: String,
    status: String,
}

#[derive(Resource, Default)]
struct PendingSnapshot(Option<bool>);
