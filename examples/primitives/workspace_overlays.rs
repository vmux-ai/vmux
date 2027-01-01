use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use dioxus::prelude::*;
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves renderer-free workspace tabs, docked/overlay resizable side panels, and stacked
// blocking/non-blocking overlays with outside-click dismissal via LayoutPlugin.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: Workspace & Overlays").into(),
        width: 800,
        height: 560,
        startup_page: Some(&OVERLAYS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }
    App::new()
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            LayoutPlugin::default(),
            WorkspaceOverlaysExamplePlugin,
        ))
        .run();
}

static OVERLAYS_PAGE: Page = Page {
    url: "app://primitive-workspace-overlays/",
    component: OverlaysView,
    title: "Workspace Overlays",
    permissions: &[
        OverlaysUiState::PERMISSION,
        PickTabEvent::PERMISSION,
        TogglePanelEvent::PERMISSION,
        TogglePanelModeEvent::PERMISSION,
        ResizePanelEvent::PERMISSION,
        OpenOverlayEvent::PERMISSION,
        DismissOutsideEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct WorkspaceOverlaysExamplePlugin;

impl Plugin for WorkspaceOverlaysExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            OverlaysUiState,
            (
                PickTabEvent,
                TogglePanelEvent,
                TogglePanelModeEvent,
                ResizePanelEvent,
                OpenOverlayEvent,
                DismissOutsideEvent,
            ),
        >::default())
            .insert_resource(ActiveTabState {
                active: "main".into(),
            })
            .add_systems(Startup, seed_workspace)
            .add_observer(on_pick_tab)
            .add_observer(on_toggle_panel)
            .add_observer(on_toggle_panel_mode)
            .add_observer(on_resize_panel)
            .add_observer(on_open_overlay)
            .add_observer(on_dismiss_outside)
            .add_systems(Update, (track_tab_selection, publish_state).chain());
    }
}

#[component]
fn OverlaysView() -> Element {
    let binding = use_ui_state::<OverlaysUiState>();
    let state = binding.state.read().clone();
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "LayoutPlugin — Tabs, SidePanel & Overlays" }
                p { class: "text-xs text-zinc-400",
                    "Switch workspace tabs, resize or dock the right side panel, and test outside-click dismissal on stacked blocking vs non-blocking overlays."
                }
            }
            div { class: "flex items-center gap-2 border-b border-zinc-800 pb-3",
                for tab in state.tabs {
                    button {
                        class: if tab.active {
                            "rounded-lg bg-blue-600 px-3.5 py-1.5 text-xs font-medium text-white cursor-pointer"
                        } else {
                            "rounded-lg border border-zinc-800 bg-zinc-900 hover:bg-zinc-800 px-3.5 py-1.5 text-xs font-medium text-zinc-300 cursor-pointer"
                        },
                        onclick: {
                            let id = tab.id.clone();
                            move |_| {
                                let _ = send_ui_event(&PickTabEvent { id: id.clone() });
                            }
                        },
                        "Tab: {tab.id}"
                    }
                }
            }
            div { class: "grid grid-cols-2 gap-4",
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                    div { class: "flex items-center justify-between",
                        h2 { class: "text-sm font-semibold text-zinc-100", "Right SidePanel" }
                        span {
                            class: if state.panel_open {
                                "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2.5 py-0.5 text-xs text-emerald-300"
                            } else {
                                "rounded-full bg-zinc-800 border border-zinc-700 px-2.5 py-0.5 text-xs text-zinc-400"
                            },
                            if state.panel_open { "Open ({state.panel_mode})" } else { "Closed ({state.panel_mode})" }
                        }
                    }
                    div { class: "text-xs font-mono text-zinc-400",
                        "SidePanelSize.current = {state.panel_width}px"
                    }
                    div { class: "flex flex-wrap gap-2",
                        button {
                            class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                            onclick: move |_| {
                                let _ = send_ui_event(&TogglePanelEvent {});
                            },
                            if state.panel_open { "Close Panel" } else { "Open Panel" }
                        }
                        button {
                            class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3 py-1.5 text-xs font-medium text-zinc-200 cursor-pointer",
                            onclick: move |_| {
                                let _ = send_ui_event(&TogglePanelModeEvent {});
                            },
                            "Switch Mode"
                        }
                        for width in [280_u32, 360, 440] {
                            button {
                                class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-2.5 py-1.5 text-xs font-mono text-zinc-200 cursor-pointer",
                                onclick: move |_| {
                                    let _ = send_ui_event(&ResizePanelEvent { width });
                                },
                                "{width}px"
                            }
                        }
                    }
                }
                div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 space-y-3",
                    div { class: "flex items-center justify-between",
                        h2 { class: "text-sm font-semibold text-zinc-100", "Overlay Stack" }
                        button {
                            class: "rounded-lg bg-amber-600 hover:bg-amber-500 px-3 py-1.5 text-xs font-medium text-white cursor-pointer",
                            onclick: move |_| {
                                let _ = send_ui_event(&DismissOutsideEvent {});
                            },
                            "Dismiss Outside (10, 10)"
                        }
                    }
                    div { class: "space-y-2",
                        for overlay in state.overlays {
                            div { class: "flex items-center justify-between rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-2.5",
                                div { class: "space-y-0.5",
                                    div { class: "flex items-center gap-2",
                                        span { class: "text-xs font-mono text-zinc-100", "{overlay.id}" }
                                        span { class: "text-[11px] text-zinc-400",
                                            if overlay.blocking { "(blocking)" } else { "(non-blocking)" }
                                        }
                                    }
                                    div { class: "text-[11px] font-mono text-zinc-500", "bounds: {overlay.bounds}" }
                                }
                                div { class: "flex items-center gap-2",
                                    span {
                                        class: if overlay.open {
                                            "rounded-full bg-emerald-600/25 border border-emerald-500/40 px-2 py-0.5 text-[11px] text-emerald-300"
                                        } else {
                                            "rounded-full bg-zinc-800 border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-400"
                                        },
                                        if overlay.open { "Open" } else { "Closed" }
                                    }
                                    if !overlay.open {
                                        button {
                                            class: "rounded border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-2 py-1 text-[11px] text-zinc-100 cursor-pointer",
                                            onclick: {
                                                let id = overlay.id.clone();
                                                move |_| {
                                                    let _ = send_ui_event(&OpenOverlayEvent { id: id.clone() });
                                                }
                                            },
                                            "Open"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn seed_workspace(
    mut commands: Commands,
    mut select_tab: MessageWriter<SelectWorkspaceTab>,
    mut toggle_panel: MessageWriter<ToggleSidePanel>,
    mut resize_panel: MessageWriter<ResizeSidePanel>,
    mut open_overlay: MessageWriter<OpenOverlay>,
) {
    let main_tab = commands
        .spawn((WorkspaceTab, WorkspaceTabId("main".into())))
        .id();
    let logs_tab = commands
        .spawn((WorkspaceTab, WorkspaceTabId("logs".into())))
        .id();
    let inspector = commands
        .spawn((
            DemoInspectorPanel,
            SidePanel,
            SidePanelEdge::Right,
            SidePanelMode::Docked,
            SidePanelOpen(false),
            SidePanelSize::default(),
        ))
        .id();
    let palette = commands
        .spawn((
            Overlay,
            OverlayId("command-palette".into()),
            OverlayOpen(false),
            OverlayPlacement::Viewport {
                anchor: ViewportAnchor::Top,
                inset: OverlayInset::default(),
            },
            OverlaySize::default(),
            OverlayBehavior::default(),
        ))
        .id();
    let note = commands
        .spawn((
            Overlay,
            OverlayId("quick-note".into()),
            OverlayOpen(false),
            OverlayPlacement::At {
                x: 920.0,
                y: 420.0,
                anchor: ViewportAnchor::TopLeft,
            },
            OverlaySize {
                width: 320.0,
                height: 220.0,
            },
            OverlayBehavior {
                blocking: false,
                ..Default::default()
            },
        ))
        .id();
    let root = commands
        .spawn((
            OverlayDemoRoot,
            Name::new("Workspace"),
            OverlayViewport::default(),
            Children::spawn((
                WithRelated::new([main_tab, logs_tab]),
                Spawn((WorkspaceTab, WorkspaceTabId("metrics".into()))),
                WithRelated::new([inspector, palette, note]),
            )),
        ))
        .id();
    select_tab.write(SelectWorkspaceTab {
        root,
        tab: logs_tab,
    });
    toggle_panel.write(ToggleSidePanel { panel: inspector });
    resize_panel.write(ResizeSidePanel {
        panel: inspector,
        size: 360.0,
    });
    open_overlay.write(OpenOverlay {
        overlay: palette,
        previous_focus: Some(main_tab),
    });
    open_overlay.write(OpenOverlay {
        overlay: note,
        previous_focus: Some(palette),
    });
}

fn on_pick_tab(
    trigger: On<UiEvent<PickTabEvent>>,
    roots: Query<Entity, With<OverlayDemoRoot>>,
    tabs: Query<(Entity, &WorkspaceTabId), With<WorkspaceTab>>,
    mut select_tab: MessageWriter<SelectWorkspaceTab>,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    let wanted = &trigger.event().id;
    if let Some((tab, _)) = tabs.iter().find(|(_, id)| &id.0 == wanted) {
        select_tab.write(SelectWorkspaceTab { root, tab });
    }
}

fn on_toggle_panel(
    _trigger: On<UiEvent<TogglePanelEvent>>,
    panels: Query<Entity, With<DemoInspectorPanel>>,
    mut toggle: MessageWriter<ToggleSidePanel>,
) {
    if let Ok(panel) = panels.single() {
        toggle.write(ToggleSidePanel { panel });
    }
}

fn on_toggle_panel_mode(
    _trigger: On<UiEvent<TogglePanelModeEvent>>,
    panels: Query<(Entity, &SidePanelMode), With<DemoInspectorPanel>>,
    mut set_mode: MessageWriter<SetSidePanelMode>,
) {
    if let Ok((panel, mode)) = panels.single() {
        let next = match mode {
            SidePanelMode::Docked => SidePanelMode::Overlay,
            SidePanelMode::Overlay => SidePanelMode::Docked,
        };
        set_mode.write(SetSidePanelMode { panel, mode: next });
    }
}

fn on_resize_panel(
    trigger: On<UiEvent<ResizePanelEvent>>,
    panels: Query<Entity, With<DemoInspectorPanel>>,
    mut resize: MessageWriter<ResizeSidePanel>,
) {
    if let Ok(panel) = panels.single() {
        resize.write(ResizeSidePanel {
            panel,
            size: trigger.event().width as f32,
        });
    }
}

fn on_open_overlay(
    trigger: On<UiEvent<OpenOverlayEvent>>,
    overlays: Query<(Entity, &OverlayId), With<Overlay>>,
    mut open: MessageWriter<OpenOverlay>,
) {
    let wanted = &trigger.event().id;
    if let Some((overlay, _)) = overlays.iter().find(|(_, id)| &id.0 == wanted) {
        open.write(OpenOverlay {
            overlay,
            previous_focus: None,
        });
    }
}

// Dismisses the topmost dismissible overlay when a click lands outside its bounds.
fn on_dismiss_outside(
    _trigger: On<UiEvent<DismissOutsideEvent>>,
    mut dismiss: MessageWriter<DismissOutsideOverlay>,
) {
    dismiss.write(DismissOutsideOverlay {
        point: Vec2::new(10.0, 10.0),
    });
}

fn track_tab_selection(
    mut events: MessageReader<WorkspaceTabSelected>,
    tabs: Query<&WorkspaceTabId, With<WorkspaceTab>>,
    mut active: ResMut<ActiveTabState>,
) {
    for event in events.read() {
        if let Ok(id) = tabs.get(event.tab) {
            active.active = id.0.clone();
        }
    }
}

type OverlayQuery<'a> = (
    &'a OverlayId,
    &'a OverlayOpen,
    &'a OverlayBehavior,
    Option<&'a OverlayBounds>,
);

fn publish_state(
    tabs: Query<&WorkspaceTabId, With<WorkspaceTab>>,
    active: Res<ActiveTabState>,
    panels: Query<(&SidePanelOpen, &SidePanelMode, &SidePanelSize), With<DemoInspectorPanel>>,
    overlays: Query<OverlayQuery<'_>, With<Overlay>>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<OverlaysUiState>,
) {
    let Ok((panel_open, panel_mode, panel_size)) = panels.single() else {
        return;
    };
    let mut tab_rows: Vec<TabRow> = tabs
        .iter()
        .map(|id| TabRow {
            id: id.0.clone(),
            active: id.0 == active.active,
        })
        .collect();
    tab_rows.sort_by(|a, b| a.id.cmp(&b.id));

    let mut overlay_rows: Vec<OverlayRow> = overlays
        .iter()
        .map(|(id, open, behavior, bounds)| OverlayRow {
            id: id.0.clone(),
            open: open.0,
            blocking: behavior.blocking,
            bounds: bounds.map_or_else(
                || "uncomputed".into(),
                |b| format!("({:.0}, {:.0}) {:.0}×{:.0}", b.x, b.y, b.width, b.height),
            ),
        })
        .collect();
    overlay_rows.sort_by(|a, b| a.id.cmp(&b.id));

    writer.sync_all(
        pages,
        &OverlaysUiState {
            tabs: tab_rows,
            panel_open: panel_open.0,
            panel_mode: format!("{panel_mode:?}"),
            panel_width: panel_size.current.round() as u32,
            overlays: overlay_rows,
        },
    );
}

#[derive(Component)]
struct OverlayDemoRoot;

#[derive(Component)]
struct DemoInspectorPanel;

#[derive(Resource)]
struct ActiveTabState {
    active: String,
}

#[contract(Default, Eq)]
struct TabRow {
    id: String,
    active: bool,
}

#[contract(Default, Eq)]
struct OverlayRow {
    id: String,
    open: bool,
    blocking: bool,
    bounds: String,
}

#[ui_state(Default, Eq)]
struct OverlaysUiState {
    tabs: Vec<TabRow>,
    panel_open: bool,
    panel_mode: String,
    panel_width: u32,
    overlays: Vec<OverlayRow>,
}

#[ui_event(Eq)]
struct PickTabEvent {
    id: String,
}

#[ui_event(Eq)]
struct TogglePanelEvent {}

#[ui_event(Eq)]
struct TogglePanelModeEvent {}

#[ui_event(Eq)]
struct ResizePanelEvent {
    width: u32,
}

#[ui_event(Eq)]
struct OpenOverlayEvent {
    id: String,
}

#[ui_event(Eq)]
struct DismissOutsideEvent {}
