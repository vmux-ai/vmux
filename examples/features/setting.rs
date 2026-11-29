use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::profile::{ActiveProfile, Profile, ProfileDirectories, ProfilePaths};
use vmux_app::prelude::*;
use vmux_app::setting::{
    AppSettings, ColorScheme, SearchEngineSetting, SettingsRuntimePlugin, SettingsSaveRequest,
};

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

struct SettingsDemoPlugin;

impl Plugin for SettingsDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SettingsRuntimePlugin,
            UiStatePlugin::<SettingsDemoUiState>::default(),
            UiIpcEventPlugin::<SetColorSchemeEvent>::default(),
            UiIpcEventPlugin::<SetSearchEngineEvent>::default(),
            UiIpcEventPlugin::<AdjustRadiusEvent>::default(),
        ))
        .add_systems(PreStartup, seed_temp_profile)
        .add_observer(on_set_color_scheme)
        .add_observer(on_set_search_engine)
        .add_observer(on_adjust_radius)
        .add_systems(Update, publish_settings);
    }
}

fn seed_temp_profile(status: Res<SettingsDemoStatus>, mut commands: Commands) {
    let profile = Profile::named("demo");
    let paths = ProfilePaths::at(profile.clone(), status._temp.path().to_path_buf());
    commands.spawn((
        Name::new("Demo profile"),
        ActiveProfile(profile),
        ProfileDirectories(paths),
    ));
}

fn on_set_color_scheme(
    trigger: On<UiIpcInput<SetColorSchemeEvent>>,
    mut settings: ResMut<AppSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut status: ResMut<SettingsDemoStatus>,
) {
    let mode = trigger.event().mode.as_str();
    match settings.apply_update(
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
    trigger: On<UiIpcInput<SetSearchEngineEvent>>,
    mut settings: ResMut<AppSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut status: ResMut<SettingsDemoStatus>,
) {
    let engine = trigger.event().engine.trim();
    if engine.is_empty() {
        return;
    }
    match settings.apply_update(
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
    trigger: On<UiIpcInput<AdjustRadiusEvent>>,
    mut settings: ResMut<AppSettings>,
    mut saves: MessageWriter<SettingsSaveRequest>,
    mut status: ResMut<SettingsDemoStatus>,
) {
    let next = (settings.layout.radius + trigger.event().delta as f32).clamp(0.0, 24.0);
    match settings.apply_update("layout.radius", serde_json::json!(next)) {
        Ok(()) => {
            saves.write(SettingsSaveRequest);
            status.status = format!("Updated layout.radius = {next:.1}");
        }
        Err(error) => {
            status.status = format!("Rejected: {error}");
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

fn publish_settings(
    settings: Res<AppSettings>,
    status: Res<SettingsDemoStatus>,
    search: Query<&SearchEngineSetting>,
    changed_search: Query<(), Changed<SearchEngineSetting>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    updated_pages: ReadyOrUpdatedPages,
    mut writer: UiStateWriter<SettingsDemoUiState>,
) {
    if !settings.is_changed()
        && !status.is_changed()
        && changed_search.is_empty()
        && updated_pages.is_empty()
    {
        return;
    }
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
    let ron_preview = settings
        .sparse_with_defaults(&AppSettings::default())
        .unwrap_or_else(|error| format!("Serialize error: {error}"));

    for page in &pages {
        writer.push(
            page,
            SettingsDemoUiState {
                config_path: status.config_path.clone(),
                color_scheme: color_scheme.clone(),
                search_engine: search_engine.clone(),
                layout_radius: layout_radius.clone(),
                ron_preview: ron_preview.clone(),
                status: status.status.clone(),
            },
        );
    }
}

#[component]
fn SettingsPageView() -> Element {
    let binding = use_ui_state::<SettingsDemoUiState>();
    let state = binding.state.read().clone();
    let mut engine_draft = use_signal(|| String::from("duckduckgo"));
    rsx! {
        div { class: "root",
            h1 { "Vmux Settings Studio (vmux_setting)" }
            p { class: "meta", "Config file: {state.config_path}" }
            p { class: "meta", "{state.status}" }
            div { class: "row",
                span { class: "label", "Color Scheme: {state.color_scheme}" }
                for mode in ["device", "light", "dark"] {
                    button {
                        onclick: move |_| {
                            let _ = send_ui_event(&SetColorSchemeEvent {
                                mode: mode.to_string(),
                            });
                        },
                        "{mode}"
                    }
                }
            }
            div { class: "row",
                span { class: "label", "Layout Radius: {state.layout_radius}px" }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&AdjustRadiusEvent { delta: -2 });
                    },
                    "-2"
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&AdjustRadiusEvent { delta: 2 });
                    },
                    "+2"
                }
            }
            div { class: "row",
                input {
                    value: "{engine_draft}",
                    placeholder: "Search engine (google, duckduckgo, kagi...)",
                    oninput: move |event| engine_draft.set(event.value()),
                }
                button {
                    onclick: move |_| {
                        let _ = send_ui_event(&SetSearchEngineEvent {
                            engine: engine_draft(),
                        });
                    },
                    "Set Search Engine ({state.search_engine})"
                }
            }
            h2 { "Serialized settings.ron Diff" }
            pre { class: "ron", "{state.ron_preview}" }
        }
    }
}

static SETTINGS_PAGE: Page = Page {
    permissions: &[
        SettingsDemoUiState::PERMISSION,
        SetColorSchemeEvent::PERMISSION,
        SetSearchEngineEvent::PERMISSION,
        AdjustRadiusEvent::PERMISSION,
        vmux_app::api::PageReady::PERMISSION,
    ],
    ..Page::pane("app://feature-setting/", SettingsPageView).titled("Settings")
};

const CSS: &str = "body{background:#111318;color:#f3f4f6;font-family:system-ui,sans-serif;padding:24px}.row{display:flex;gap:8px;align-items:center;margin:12px 0}.label{min-width:220px}input{flex:1;padding:8px 12px;border-radius:8px;border:1px solid #334155;background:#1e293b;color:#fff}button{padding:8px 14px;border-radius:8px;border:1px solid #334155;background:#2563eb;color:#fff;cursor:pointer}.ron{background:#181b22;border:1px solid #1f2937;border-radius:8px;padding:12px;font-family:monospace;white-space:pre-wrap}.meta{color:#94a3b8;font-size:13px}";

fn main() {
    let temp = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::at(Profile::named("demo"), temp.path().to_path_buf());
    let config_path = paths.settings().display().to_string();

    let mut config = WindowHostConfig::new("Vmux Settings Studio")
        .size(800, 560)
        .page(&SETTINGS_PAGE)
        .stylesheet(CSS);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless();
    }

    App::new()
        .insert_resource(SettingsDemoStatus {
            _temp: temp,
            config_path,
            status: String::from("Loaded defaults; edits persist to temp settings.ron"),
        })
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            SettingsDemoPlugin,
        ))
        .run();
}
