use bevy_ecs::prelude::*;
use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_sdk::prelude::*;
use vmux_sdk::window::tray::{
    TrayConfig, TrayIconData, TrayItem, TrayItemSelected, TrayItemUpdate, WindowTrayPlugin,
    WindowTraySet,
};

fn main() {
    let mut config = DesktopConfig {
        title: ("SDK Primitive: TrayPlugin").into(),
        width: 640,
        height: 440,
        startup_page: Some(&TRAY_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    let icon = TrayIconData::from_rgba([244, 244, 245, 255].repeat(16 * 16), 16, 16);
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            WindowTrayPlugin::new(TrayConfig::new("Vmux SDK Tray Demo").with_icon(icon, true)),
            TrayExamplePlugin,
        ))
        .run();
}

static TRAY_PAGE: Page = Page {
    url: "app://primitive-tray/",
    component: TrayView,
    title: "System Tray",
    permissions: &[
        TrayDemoUiState::PERMISSION,
        ToggleEnabledEvent::PERMISSION,
        RenameLabelEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct TrayExamplePlugin;

impl Plugin for TrayExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            TrayDemoUiState,
            (ToggleEnabledEvent, RenameLabelEvent),
        >::default())
            .init_resource::<SelectionLog>()
            .add_systems(Startup, seed_items.before(WindowTraySet::Setup))
            .add_observer(on_toggle_enabled)
            .add_observer(on_rename_label)
            .add_systems(Update, (record_selections, publish_state).chain());
    }
}

#[component]
fn TrayView() -> Element {
    let binding = use_ui_state::<TrayDemoUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "vmux_window::tray::WindowTrayPlugin" }
                p { class: "text-xs text-zinc-400",
                    "Canonical TrayItem entities bound to native OS tray menu entries via TrayItemUpdate and TrayItemSelected."
                }
            }
            div { class: "space-y-2",
                for item in state.items {
                    div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-900 px-4 py-3",
                        div {
                            div { class: "text-sm font-medium text-zinc-100", "{item.label}" }
                            div { class: "text-xs font-mono text-zinc-500", "id={item.id}" }
                        }
                        div { class: "flex items-center gap-2",
                            button {
                                class: "rounded-md border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs text-zinc-200 cursor-pointer",
                                onclick: {
                                    let id = item.id.clone();
                                    let next = !item.enabled;
                                    move |_| {
                                        let _ = send_ui_event(&ToggleEnabledEvent {
                                            id: id.clone(),
                                            enabled: next,
                                        });
                                    }
                                },
                                if item.enabled { "Disable" } else { "Enable" }
                            }
                            button {
                                class: "rounded-md bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs text-white cursor-pointer",
                                onclick: {
                                    let id = item.id.clone();
                                    let label = format!("{} *", item.label);
                                    move |_| {
                                        let _ = send_ui_event(&RenameLabelEvent {
                                            id: id.clone(),
                                            label: label.clone(),
                                        });
                                    }
                                },
                                "Mark"
                            }
                        }
                    }
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900/60 p-4 space-y-1",
                div { class: "text-xs font-mono uppercase tracking-wider text-zinc-500", "Selected events" }
                if state.selections.is_empty() {
                    p { class: "text-xs text-zinc-500", "No tray clicks recorded yet." }
                } else {
                    for entry in state.selections {
                        div { class: "text-xs font-mono text-zinc-200", "{entry}" }
                    }
                }
            }
        }
    }
}

fn seed_items(mut commands: Commands) {
    commands.spawn((
        Name::new("Tray status"),
        TrayItem::new("status", "Status: Ready", true, 0),
    ));
    commands.spawn((
        Name::new("Tray pause"),
        TrayItem::new("pause", "Pause Sync", true, 1).with_separator_before(),
    ));
    commands.spawn((
        Name::new("Tray quit"),
        TrayItem::new("quit", "Quit App", true, 2).with_separator_before(),
    ));
}

fn on_toggle_enabled(
    trigger: On<UiEvent<ToggleEnabledEvent>>,
    mut updates: MessageWriter<TrayItemUpdate>,
) {
    updates.write(TrayItemUpdate::enabled(
        trigger.event().id.clone(),
        trigger.event().enabled,
    ));
}

fn on_rename_label(
    trigger: On<UiEvent<RenameLabelEvent>>,
    mut updates: MessageWriter<TrayItemUpdate>,
) {
    updates.write(TrayItemUpdate::label(
        trigger.event().id.clone(),
        trigger.event().label.clone(),
    ));
}

fn record_selections(mut reader: MessageReader<TrayItemSelected>, mut log: ResMut<SelectionLog>) {
    for event in reader.read() {
        log.entries.push(event.id.clone());
    }
}

fn publish_state(
    items: Query<&TrayItem>,
    log: Res<SelectionLog>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<TrayDemoUiState>,
) {
    let mut rows: Vec<(u32, TrayItemRow)> = items
        .iter()
        .map(|item| {
            (
                item.order,
                TrayItemRow {
                    id: item.id.clone(),
                    label: item.label.clone(),
                    enabled: item.enabled,
                },
            )
        })
        .collect();
    rows.sort_by_key(|(order, _)| *order);
    let items = rows.into_iter().map(|(_, row)| row).collect();
    writer.sync_all(
        pages,
        &TrayDemoUiState {
            items,
            selections: log.entries.clone(),
        },
    );
}

#[derive(Resource, Default)]
struct SelectionLog {
    entries: Vec<String>,
}

#[contract(Default, Eq)]
struct TrayItemRow {
    id: String,
    label: String,
    enabled: bool,
}

#[ui_state(Default, Eq)]
struct TrayDemoUiState {
    items: Vec<TrayItemRow>,
    selections: Vec<String>,
}

#[ui_event(Eq)]
struct ToggleEnabledEvent {
    id: String,
    enabled: bool,
}

#[ui_event(Eq)]
struct RenameLabelEvent {
    id: String,
    label: String,
}
