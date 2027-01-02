use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::host::{ActiveProfile, Paths, Profile, ProfileDirectories, SettingsFile};
use vmux_app::prelude::*;
use vmux_app::setting::{
    AppSettings, ColorScheme, SearchEngineSetting, SettingsRuntimePlugin, SettingsSaveRequest,
};
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Launch a settings editor that saves sparse RON diffs into a temporary profile directory.
    let temp = tempfile::tempdir().unwrap();
    let paths = Paths::from((Profile::from("demo"), temp.path().to_path_buf()));
    let config_path = PathBuf::from(SettingsFile(&paths)).display().to_string();

    let mut config = DesktopConfig {
        title: ("Vmux Settings Studio").into(),
        width: 800,
        height: 560,
        startup_page: Some(&SETTINGS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(SettingsDemoStatus {
            _temp: temp,
            config_path,
            status: String::from("Loaded defaults; edits persist to temp settings.ron"),
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            SettingsDemoPlugin,
        ))
        .run();
}

static SETTINGS_PAGE: Page = Page {
    url: "app://feature-setting/",
    component: SettingsPageView,
    title: "Settings",
    permissions: &[
        SettingsDemoUiState::PERMISSION,
        SetColorSchemeEvent::PERMISSION,
        SetSearchEngineEvent::PERMISSION,
        AdjustRadiusEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Composes SettingsRuntimePlugin with UI mutations and live sparse RON previewing.
struct SettingsDemoPlugin;

impl Plugin for SettingsDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SettingsRuntimePlugin,
            UiPlugin::<
                SettingsDemoUiState,
                (SetColorSchemeEvent, SetSearchEngineEvent, AdjustRadiusEvent),
            >::default(),
        ))
        .add_systems(PreStartup, seed_temp_profile)
        .add_observer(on_set_color_scheme)
        .add_observer(on_set_search_engine)
        .add_observer(on_adjust_radius)
        .add_systems(Update, publish_settings);
    }
}

#[component]
fn SettingsPageView() -> Element {
    let binding = use_ui_state::<SettingsDemoUiState>();
    let state = binding.state.read().clone();
    let mut engine_draft = use_signal(|| String::from("duckduckgo"));
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Settings Studio (vmux_setting)" }
            div { class: "space-y-1 text-sm text-zinc-400",
                p { "Config file: {state.config_path}" }
                p { "{state.status}" }
            }
            div { class: "flex items-center gap-2",
                span { class: "min-w-56 text-sm text-zinc-200", "Color Scheme: {state.color_scheme}" }
                for mode in ["device", "light", "dark"] {
                    button {
                        class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-1.5 text-sm font-medium text-white cursor-pointer",
                        onclick: move |_| {
                            let _ = send_ui_event(&SetColorSchemeEvent {
                                mode: mode.to_string(),
                            });
                        },
                        "{mode}"
                    }
                }
            }
            div { class: "flex items-center gap-2",
                span { class: "min-w-56 text-sm text-zinc-200", "Layout Radius: {state.layout_radius}px" }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-1.5 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&AdjustRadiusEvent { delta: -2 });
                    },
                    "-2"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-1.5 text-sm font-medium text-zinc-100 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&AdjustRadiusEvent { delta: 2 });
                    },
                    "+2"
                }
            }
            div { class: "flex items-center gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{engine_draft}",
                    placeholder: "Search engine (google, duckduckgo, kagi...)",
                    oninput: move |event| engine_draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&SetSearchEngineEvent {
                            engine: engine_draft(),
                        });
                    },
                    "Set Search Engine ({state.search_engine})"
                }
            }
            h2 { class: "pt-2 text-sm font-semibold uppercase tracking-wide text-zinc-400", "Serialized settings.ron Diff" }
            pre { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-3 font-mono text-xs text-zinc-200 whitespace-pre-wrap", "{state.ron_preview}" }
        }
    }
}

fn seed_temp_profile(status: Res<SettingsDemoStatus>, mut commands: Commands) {
    let profile = Profile::from("demo");
    let paths = Paths::from((profile.clone(), status._temp.path().to_path_buf()));
    commands.spawn((
        Name::new("Demo profile"),
        ActiveProfile(profile),
        ProfileDirectories(paths),
    ));
}

fn on_set_color_scheme(
    trigger: On<UiEvent<SetColorSchemeEvent>>,
    mut settings: ResMut<AppSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut status: ResMut<SettingsDemoStatus>,
) {
    let mode = trigger.event().mode.as_str();
    match vmux_app::setting::AppSettingsMut(&mut settings).apply_update(
        "appearance.mode",
        serde_json::Value::String(mode.to_string()),
    ) {
        Ok(()) => {
            saves.write(SettingsSaveRequest);
            status.status = format!("Updated appearance.mode = {mode}");
        }
        Err(error) => {
            status.status = format!("Rejected: {error}");
        }
    }
}

fn on_set_search_engine(
    trigger: On<UiEvent<SetSearchEngineEvent>>,
    mut settings: ResMut<AppSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut status: ResMut<SettingsDemoStatus>,
) {
    let engine = trigger.event().engine.trim();
    if engine.is_empty() {
        return;
    }
    match vmux_app::setting::AppSettingsMut(&mut settings).apply_update(
        "browser.search_engine",
        serde_json::Value::String(engine.to_string()),
    ) {
        Ok(()) => {
            saves.write(SettingsSaveRequest);
            status.status = format!("Updated browser.search_engine = {engine}");
        }
        Err(error) => {
            status.status = format!("Rejected: {error}");
        }
    }
}

fn on_adjust_radius(
    trigger: On<UiEvent<AdjustRadiusEvent>>,
    mut settings: ResMut<AppSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut status: ResMut<SettingsDemoStatus>,
) {
    let next = (settings.layout.radius + trigger.event().delta as f32).clamp(0.0, 24.0);
    match vmux_app::setting::AppSettingsMut(&mut settings)
        .apply_update("layout.radius", serde_json::json!(next))
    {
        Ok(()) => {
            saves.write(SettingsSaveRequest);
            status.status = format!("Updated layout.radius = {next:.1}");
        }
        Err(error) => {
            status.status = format!("Rejected: {error}");
        }
    }
}

fn publish_settings(
    settings: Res<AppSettings>,
    status: Res<SettingsDemoStatus>,
    search: Query<&SearchEngineSetting>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<SettingsDemoUiState>,
) {
    let color_scheme = match settings.appearance.mode {
        ColorScheme::Device => "device",
        ColorScheme::Light => "light",
        ColorScheme::Dark => "dark",
    }
    .to_string();
    let search_engine = search
        .single()
        .map(|setting| setting.0.clone())
        .unwrap_or_else(|_| settings.browser.search_engine.clone());
    let layout_radius = format!("{:.1}", settings.layout.radius);
    let ron_preview = vmux_app::setting::AppSettingsSparse(&settings)
        .sparse_with_defaults(&AppSettings::default())
        .unwrap_or_else(|error| format!("Serialize error: {error}"));

    writer.sync_all(
        pages,
        &SettingsDemoUiState {
            config_path: status.config_path.clone(),
            color_scheme,
            search_engine,
            layout_radius,
            ron_preview,
            status: status.status.clone(),
        },
    );
}

#[ui_state(Default, Eq)]
struct SettingsDemoUiState {
    config_path: String,
    color_scheme: String,
    search_engine: String,
    layout_radius: String,
    ron_preview: String,
    status: String,
}

#[ui_event(Eq)]
struct SetColorSchemeEvent {
    mode: String,
}

#[ui_event(Eq)]
struct SetSearchEngineEvent {
    engine: String,
}

#[ui_event(Eq)]
struct AdjustRadiusEvent {
    delta: i32,
}

#[derive(Resource)]
struct SettingsDemoStatus {
    _temp: tempfile::TempDir,
    config_path: String,
    status: String,
}
