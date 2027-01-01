use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::{EffectiveStartupUrl, Ready};
use vmux_app::manifest::CompositionPlugin;
use vmux_app::manifest::hosting::{
    Contract, HostedApplication, HostedApplicationReady, HostingPlugin, Package,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves pinned web-package validation against a host Contract, attaching Ready and
// EffectiveStartupUrl to the HostedApplication entity and publishing HostedApplicationReady.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: HostingPlugin").into(),
        width: 760,
        height: 540,
        startup_page: Some(&WEB_HOST_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            CompositionPlugin::default(),
            HostingPlugin::new(
                Contract::from(SDK_REVISION),
                Package::try_from(PACKAGE).unwrap(),
            ),
            ManifestWebHostExamplePlugin,
        ))
        .run();
}

const SDK_REVISION: &str = "1111111111111111111111111111111111111111";

static WEB_HOST_PAGE: Page = Page {
    url: "app://primitive-manifest-web-host/",
    component: ManifestWebHostView,
    title: "Web Host Package",
    permissions: &[
        ManifestWebHostUiState::PERMISSION,
        CheckPackageEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct ManifestWebHostExamplePlugin;

impl Plugin for ManifestWebHostExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<ManifestWebHostUiState, CheckPackageEvent>::default())
            .insert_resource(HostCheckState {
                ready_message_seen: false,
                preset: "valid".into(),
                check_ok: true,
                check_detail:
                    "Select a sample package envelope to test Package::try_parse against Contract."
                        .into(),
            })
            .add_observer(on_check_package)
            .add_systems(Update, (observe_ready, publish_state).chain());
    }
}

#[component]
fn ManifestWebHostView() -> Element {
    let binding = use_ui_state::<ManifestWebHostUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "HostingPlugin — Package & Contract" }
                p { class: "text-xs text-zinc-400",
                    "Validates a pinned Package envelope against Contract::new(revision), marks HostedApplication Ready, and emits HostedApplicationReady."
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                div { class: "flex items-center justify-between",
                    span { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "HostedApplication Entity" }
                    div { class: "flex gap-2",
                        span {
                            class: if state.ready {
                                "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs font-medium text-emerald-300"
                            } else {
                                "rounded-full bg-amber-600/25 border border-amber-500/40 px-2.5 py-0.5 text-xs font-medium text-amber-300"
                            },
                            if state.ready { "Ready" } else { "Pending" }
                        }
                        span {
                            class: if state.ready_message_seen {
                                "rounded-full bg-blue-600/25 border border-blue-500/40 px-2.5 py-0.5 text-xs font-medium text-blue-300"
                            } else {
                                "rounded-full bg-zinc-800 border border-zinc-700 px-2.5 py-0.5 text-xs text-zinc-400"
                            },
                            if state.ready_message_seen { "HostedApplicationReady ✓" } else { "Awaiting Event" }
                        }
                    }
                }
                div { class: "grid grid-cols-2 gap-3 text-xs font-mono",
                    div { class: "rounded bg-zinc-950 p-3",
                        div { class: "text-zinc-500", "EffectiveStartupUrl" }
                        div { class: "text-zinc-100 mt-1", "{state.startup_url}" }
                    }
                    div { class: "rounded bg-zinc-950 p-3",
                        div { class: "text-zinc-500", "Contract.revision()" }
                        div { class: "text-emerald-300 mt-1 truncate", "{state.contract_revision}" }
                    }
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Package Envelope Verifier" }
                div { class: "flex flex-wrap gap-2",
                    for (preset, label) in [
                        ("valid", "Matching Revision"),
                        ("wrong_rev", "Mismatched SDK Revision"),
                        ("bad_schema", "Unsupported Schema v2"),
                        ("malformed", "Malformed RON"),
                    ] {
                        button {
                            class: if state.preset == preset {
                                "rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white cursor-pointer"
                            } else {
                                "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-200 cursor-pointer"
                            },
                            onclick: move |_| {
                                let _ = send_ui_event(&CheckPackageEvent {
                                    preset: preset.into(),
                                });
                            },
                            "{label}"
                        }
                    }
                }
                div {
                    class: if state.check_ok {
                        "rounded-lg border border-emerald-500/40 bg-emerald-950/30 p-3 text-xs font-mono text-emerald-200"
                    } else {
                        "rounded-lg border border-red-500/40 bg-red-950/30 p-3 text-xs font-mono text-red-200"
                    },
                    "{state.check_detail}"
                }
            }
        }
    }
}

fn observe_ready(
    mut reader: MessageReader<HostedApplicationReady>,
    mut check: ResMut<HostCheckState>,
) {
    if reader.read().next().is_some() {
        check.ready_message_seen = true;
    }
}

fn on_check_package(
    trigger: On<UiEvent<CheckPackageEvent>>,
    contracts: Query<&Contract>,
    mut check: ResMut<HostCheckState>,
) {
    let Some(contract) = contracts.iter().next() else {
        return;
    };
    let preset = trigger.event().preset.as_str();
    check.preset = preset.into();
    let source = match preset {
        "valid" => PACKAGE,
        "wrong_rev" => PACKAGE_WRONG_REV,
        "bad_schema" => PACKAGE_BAD_SCHEMA,
        _ => "(schema_version: 1, invalid",
    };
    match Package::try_from(source) {
        Err(error) => {
            check.check_ok = false;
            check.check_detail = format!("Package::try_from failed: {error}");
        }
        Ok(package) if package.schema_version != 1 => {
            check.check_ok = false;
            check.check_detail = format!(
                "Contract rejected: unsupported schema_version={} (expected 1)",
                package.schema_version
            );
        }
        Ok(package) if package.sdk_revision != contract.sdk_revision => {
            check.check_ok = false;
            check.check_detail = format!(
                "Contract rejected: sdk_revision {} != host {}",
                package.sdk_revision, contract.sdk_revision
            );
        }
        Ok(package) => {
            check.check_ok = true;
            check.check_detail = format!(
                "Package accepted: schema v{}, entry={}, pages={}",
                package.schema_version,
                package.entry,
                package.manifest.pages.len(),
            );
        }
    }
}

fn publish_state(
    contracts: Query<&Contract>,
    check: Res<HostCheckState>,
    hosted: Query<(&EffectiveStartupUrl, Option<&Ready>), With<HostedApplication>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<ManifestWebHostUiState>,
) {
    let Some(contract) = contracts.iter().next() else {
        return;
    };
    let (startup_url, ready) = hosted
        .iter()
        .next()
        .map(|(url, ready)| (url.0.clone(), ready.is_some()))
        .unwrap_or_else(|| ("(none)".into(), false));
    writer.sync_all(
        pages,
        &ManifestWebHostUiState {
            startup_url,
            ready,
            ready_message_seen: check.ready_message_seen,
            contract_revision: contract.sdk_revision.clone(),
            preset: check.preset.clone(),
            check_ok: check.check_ok,
            check_detail: check.check_detail.clone(),
        },
    );
}

const PACKAGE: &str = r#"(
    schema_version: 1,
    sdk_revision: "1111111111111111111111111111111111111111",
    entry: "https://example.test/app/",
    manifest: (
        metadata: Some((id: "example.web", version: "1.0.0", targets: ["headless"])),
        pages: [(url: "https://example.test/app/", title: "Example", startup: true, permissions: ["PageReady"])],
    ),
)"#;

const PACKAGE_WRONG_REV: &str = r#"(
    schema_version: 1,
    sdk_revision: "2222222222222222222222222222222222222222",
    entry: "https://example.test/app/",
    manifest: (
        metadata: Some((id: "example.web", version: "1.0.0", targets: ["headless"])),
        pages: [(url: "https://example.test/app/", title: "Example", startup: true, permissions: ["PageReady"])],
    ),
)"#;

const PACKAGE_BAD_SCHEMA: &str = r#"(
    schema_version: 2,
    sdk_revision: "1111111111111111111111111111111111111111",
    entry: "https://example.test/app/",
    manifest: (
        metadata: Some((id: "example.web", version: "1.0.0", targets: ["headless"])),
        pages: [(url: "https://example.test/app/", title: "Example", startup: true, permissions: ["PageReady"])],
    ),
)"#;

#[derive(Resource)]
struct HostCheckState {
    ready_message_seen: bool,
    preset: String,
    check_ok: bool,
    check_detail: String,
}

#[ui_state(Default, Eq)]
struct ManifestWebHostUiState {
    startup_url: String,
    ready: bool,
    ready_message_seen: bool,
    contract_revision: String,
    preset: String,
    check_ok: bool,
    check_detail: String,
}

#[ui_event(Eq)]
struct CheckPackageEvent {
    preset: String,
}
