use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::api::remote::Live;
use vmux_app::feature::flag::{Configuration, Context, Decision, Source, Value};
use vmux_app::feature::{
    DevelopmentOverride, Generation, InstallationScope, OverridePolicy, Provider, Receive,
    ReleaseProvider, Tick,
};
use vmux_app::prelude::*;
use vmux_app::remote::RemoteDomainPlugin;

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

struct RemoteDemoPlugin;

impl Plugin for RemoteDemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(RemoteDemoState {
            provider: None,
            revision: 0,
            dev_override: String::from("none"),
            status: String::from("Booting remote.live feature flag evaluation"),
        })
        .insert_resource(OverridePolicy::development())
        .init_resource::<PendingSnapshot>()
        .add_plugins((
            RemoteDomainPlugin,
            UiPlugin::<RemoteDemoUiState, (PushCloudFlagEvent, SetDevOverrideEvent)>::default(),
        ))
        .add_systems(Startup, seed_provider)
        .add_observer(on_push_cloud_flag)
        .add_observer(on_set_dev_override)
        .add_systems(Update, (flush_snapshot, publish_remote).chain());
    }
}

fn seed_provider(
    mut state: ResMut<RemoteDemoState>,
    mut ticks: MessageWriter<Tick>,
    mut commands: Commands,
) {
    let provider = commands
        .spawn((Provider::bundle("production"), ReleaseProvider))
        .id();
    commands.spawn((
        Name::new("Installation"),
        InstallationScope,
        Context::installation("demo-host"),
    ));
    state.provider = Some(provider);
    ticks.write(Tick(1000));
}

fn on_push_cloud_flag(
    trigger: On<UiIpcInput<PushCloudFlagEvent>>,
    mut pending: ResMut<PendingSnapshot>,
) {
    pending.0 = Some(trigger.event().enabled);
}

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
        document: vmux_app::feature::snapshot::Document {
            schema_version: 1,
            environment: "production".into(),
            revision,
            issued_at: 1000 + revision,
            valid_until: 2000 + revision,
            flags: BTreeMap::from([("remote.live".into(), Configuration::boolean(enabled))]),
        },
    });
    state.status = format!("Pushed cloud snapshot rev {revision}: remote.live = {enabled}");
}

fn on_set_dev_override(
    trigger: On<UiIpcInput<SetDevOverrideEvent>>,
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

fn publish_remote(
    state: Res<RemoteDemoState>,
    decisions: Query<&Decision<bool>, With<Live>>,
    changed_decisions: Query<(), (With<Live>, Changed<Decision<bool>>)>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<RemoteDemoUiState>,
) {
    if !state.is_changed() && changed_decisions.is_empty() && updated_pages.is_empty() {
        return;
    }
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

    for page in &pages {
        writer.push(
            page,
            RemoteDemoUiState {
                live_enabled,
                source: source.clone(),
                revision: state.revision,
                retained_revision: retained_revision.clone(),
                dev_override: state.dev_override.clone(),
                status: state.status.clone(),
            },
        );
    }
}

#[component]
fn RemotePageView() -> Element {
    let binding = use_ui_state::<RemoteDemoUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "root",
            h1 { "Vmux Remote Admission (vmux_remote)" }
            p { class: "meta", "{state.status}" }
            div { class: "card",
                p { "remote.live decision: ", strong { "{state.live_enabled}" } }
                p { class: "meta", "Source: {state.source} | Cloud rev: {state.revision} | Retained rev: {state.retained_revision} | Override: {state.dev_override}" }
            }
            div { class: "row",
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&PushCloudFlagEvent { enabled: true });
                    },
                    "Cloud: Enable remote.live"
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&PushCloudFlagEvent { enabled: false });
                    },
                    "Cloud: Kill-switch OFF"
                }
            }
            div { class: "row",
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&SetDevOverrideEvent { mode: String::from("on") });
                    },
                    "Dev Override: ON"
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&SetDevOverrideEvent { mode: String::from("off") });
                    },
                    "Dev Override: OFF"
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&SetDevOverrideEvent { mode: String::from("none") });
                    },
                    "Clear Override"
                }
            }
        }
    }
}

static REMOTE_PAGE: Page = Page {
    permissions: &[
        RemoteDemoUiState::PERMISSION,
        PushCloudFlagEvent::PERMISSION,
        SetDevOverrideEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-remote/", RemotePageView).titled("Remote")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.card{background:#181b22;border:1px solid #1f2937;border-radius:10px;padding:16px;margin:12px 0}.row{display:flex;gap:8px;margin:12px 0}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}.meta{color:#94a3b8;font-size:13px}";

fn main() {
    let mut config = WindowHostConfig::new("Vmux Remote Admission")
        .size(760, 440)
        .page(&REMOTE_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            RemoteDemoPlugin,
        ))
        .run();
}
