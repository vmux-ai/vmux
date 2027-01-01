use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::manifest::{
    CompositionPlugin, FeatureDeclaration, FeatureManifest, ManifestPlugin, Profile, Registry,
};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves declarative feature composition by validating RON manifests, semver dependencies,
// capabilities, and permissions against an active Profile via CompositionPlugin.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: External Feature Manifest").into(),
        width: 780,
        height: 560,
        startup_page: Some(&FEATURE_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            CompositionPlugin(Profile {
                permissions: vec!["data.write".into()],
                ..Default::default()
            }),
            ManifestPlugin::<StorageFeature>::from_manifest(
                FeatureManifest::try_from(StorageFeature::SOURCE).unwrap(),
            ),
            ManifestPlugin::<NotesFeature>::from_manifest(
                FeatureManifest::try_from(NotesFeature::SOURCE).unwrap(),
            ),
            ExternalFeatureExamplePlugin,
        ))
        .run();
}

static FEATURE_PAGE: Page = Page {
    url: "app://primitive-external-feature/",
    component: ExternalFeatureView,
    title: "External Feature",
    permissions: &[
        ExternalFeatureUiState::PERMISSION,
        EvaluateManifestEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct ExternalFeatureExamplePlugin;

impl Plugin for ExternalFeatureExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<ExternalFeatureUiState, EvaluateManifestEvent>::default())
            .insert_resource(EvaluationState {
                preset: "valid".into(),
                ok: true,
                detail:
                    "Click a preset to run FeatureManifest::try_parse against the live Registry."
                        .into(),
            })
            .add_observer(on_evaluate_manifest)
            .add_systems(Update, publish_state);
    }
}

#[component]
fn ExternalFeatureView() -> Element {
    let binding = use_ui_state::<ExternalFeatureUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "ManifestPlugin & CompositionPlugin" }
                p { class: "text-xs text-zinc-400",
                    "Inspects manifests validated at startup under Profile(target=\"{state.profile_target}\") and tests candidate RON manifests live."
                }
            }
            div { class: "grid grid-cols-2 gap-4",
                for feature in state.features {
                    div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-2",
                        div { class: "flex items-center justify-between",
                            span { class: "text-sm font-mono font-semibold text-zinc-100", "{feature.id}" }
                            span { class: "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2 py-0.5 text-[11px] font-mono text-emerald-300",
                                "v{feature.version}"
                            }
                        }
                        div { class: "text-xs text-zinc-400 space-y-1 font-mono",
                            div { "provides: {feature.provides}" }
                            div { "deps: {feature.dependencies}" }
                            div { "pages: {feature.pages} | commands: {feature.commands}" }
                        }
                    }
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                h2 { class: "text-xs font-semibold uppercase tracking-wider text-zinc-400", "Live Candidate Manifest Parser" }
                div { class: "flex flex-wrap gap-2",
                    for (preset, label) in [
                        ("valid", "Valid Consumer RON"),
                        ("missing_dep", "Missing Dependency"),
                        ("invalid_ron", "Malformed RON"),
                    ] {
                        button {
                            class: if state.preset == preset {
                                "rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white cursor-pointer"
                            } else {
                                "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-200 cursor-pointer"
                            },
                            onclick: move |_| {
                                let _ = send_ui_event(&EvaluateManifestEvent {
                                    preset: preset.into(),
                                });
                            },
                            "{label}"
                        }
                    }
                }
                div {
                    class: if state.eval_ok {
                        "rounded-lg border border-emerald-500/40 bg-emerald-950/30 p-3 text-xs font-mono text-emerald-200"
                    } else {
                        "rounded-lg border border-red-500/40 bg-red-950/30 p-3 text-xs font-mono text-red-200"
                    },
                    "{state.eval_detail}"
                }
            }
        }
    }
}

fn on_evaluate_manifest(
    trigger: On<UiEvent<EvaluateManifestEvent>>,
    registries: Query<&Registry>,
    mut eval: ResMut<EvaluationState>,
) {
    let Some(registry) = registries.iter().next() else {
        return;
    };
    let preset = trigger.event().preset.as_str();
    eval.preset = preset.into();
    let source = match preset {
        "valid" => CANDIDATE_VALID,
        "missing_dep" => CANDIDATE_MISSING_DEP,
        _ => CANDIDATE_INVALID_RON,
    };
    match FeatureManifest::try_from(source) {
        Err(error) => {
            eval.ok = false;
            eval.detail = format!("Parse error: {error}");
        }
        Ok(manifest) => {
            let storage_id = vmux_manifest::manifest::RegisteredManifest::from((
                StorageFeature::MANIFEST,
                registry,
            ))
            .0
            .and_then(|m| m.metadata.as_ref())
            .map(|m| m.id.as_str())
            .unwrap_or("");
            let missing: Vec<String> = manifest
                .metadata
                .as_ref()
                .map(|meta| {
                    meta.dependencies
                        .iter()
                        .filter(|dep| dep.id != storage_id)
                        .map(|dep| format!("{} ({})", dep.id, dep.version))
                        .collect()
                })
                .unwrap_or_default();
            if missing.is_empty() {
                eval.ok = true;
                eval.detail = format!(
                    "Parsed OK — {} page(s), {} command(s); all dependencies satisfied by Registry.",
                    manifest.pages.len(),
                    manifest.commands.len(),
                );
            } else {
                eval.ok = false;
                eval.detail = format!(
                    "Parsed OK, but unresolved dependencies: {}",
                    missing.join(", "),
                );
            }
        }
    }
}

fn publish_state(
    profiles: Query<&Profile>,
    registries: Query<&Registry>,
    eval: Res<EvaluationState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<ExternalFeatureUiState>,
) {
    let Some(registry) = registries.iter().next() else {
        return;
    };
    let profile_target = profiles
        .iter()
        .next()
        .map(|profile| profile.target.clone())
        .unwrap_or_else(|| "headless".into());
    let mut features = Vec::new();
    for manifest in [
        vmux_manifest::manifest::RegisteredManifest::from((StorageFeature::MANIFEST, registry)).0,
        vmux_manifest::manifest::RegisteredManifest::from((NotesFeature::MANIFEST, registry)).0,
    ]
    .into_iter()
    .flatten()
    {
        if let Some(meta) = &manifest.metadata {
            features.push(FeatureRow {
                id: meta.id.clone(),
                version: meta.version.clone(),
                provides: if meta.provides.is_empty() {
                    "-".into()
                } else {
                    meta.provides.join(", ")
                },
                dependencies: if meta.dependencies.is_empty() {
                    "-".into()
                } else {
                    meta.dependencies
                        .iter()
                        .map(|dep| format!("{} {}", dep.id, dep.version))
                        .collect::<Vec<_>>()
                        .join(", ")
                },
                pages: manifest.pages.len() as u32,
                commands: manifest.commands.len() as u32,
            });
        }
    }
    writer.sync_all(
        pages,
        &ExternalFeatureUiState {
            profile_target,
            features,
            preset: eval.preset.clone(),
            eval_ok: eval.ok,
            eval_detail: eval.detail.clone(),
        },
    );
}

// Provider feature declaring the `storage.files` capability.
struct StorageFeature;

impl StorageFeature {
    const SOURCE: &'static str = r#"(
        metadata: Some((id: "example.storage", version: "1.2.0", provides: ["storage.files"])),
    )"#;

    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: Self::SOURCE,
        cache: || {
            static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: std::marker::PhantomData,
    };
}

// Consumer feature requiring `example.storage`, `storage.files`, and `data.write`.
struct NotesFeature;

impl NotesFeature {
    const SOURCE: &'static str = r#"(
        metadata: Some((
            id: "example.notes",
            version: "1.0.0",
            dependencies: [(id: "example.storage", version: "^1.0")],
            capabilities: ["storage.files"],
            permissions: ["data.write"],
            targets: ["headless"],
            sdk: Some(">=0.0.0, <1.0.0"),
            bevy: Some("0.20"),
        )),
        pages: [(url: "notes://", title: "Notes", permissions: ["PageReady"])],
        commands: [(id: "notes.create", label: "Create Note", group: "Notes")],
    )"#;

    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
        source: Self::SOURCE,
        cache: || {
            static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
            &CACHE
        },
        cli_commands: &[],
        marker: std::marker::PhantomData,
    };
}

const CANDIDATE_VALID: &str = r#"(
    metadata: Some((
        id: "example.tasks",
        version: "0.2.0",
        dependencies: [(id: "example.storage", version: "^1.0")],
    )),
    pages: [(url: "tasks://", title: "Tasks", permissions: ["PageReady"])],
    commands: [(id: "tasks.add", label: "Add Task", group: "Tasks")],
)"#;

const CANDIDATE_MISSING_DEP: &str = r#"(
    metadata: Some((
        id: "example.sync",
        version: "0.1.0",
        dependencies: [(id: "example.cloud", version: "^2.0")],
    )),
)"#;

const CANDIDATE_INVALID_RON: &str = "(metadata: Some((id: 123, broken";

#[derive(Resource)]
struct EvaluationState {
    preset: String,
    ok: bool,
    detail: String,
}

#[contract(Default, Eq)]
struct FeatureRow {
    id: String,
    version: String,
    provides: String,
    dependencies: String,
    pages: u32,
    commands: u32,
}

#[ui_state(Default, Eq)]
struct ExternalFeatureUiState {
    profile_target: String,
    features: Vec<FeatureRow>,
    preset: String,
    eval_ok: bool,
    eval_detail: String,
}

#[ui_event(Eq)]
struct EvaluateManifestEvent {
    preset: String,
}
