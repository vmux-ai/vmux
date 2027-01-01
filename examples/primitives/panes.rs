use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_app::ecs::LastActivatedAt;
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

// Solves split-pane workspace modeling with scoped pane selection, LastActivatedAt tracking,
// and directional neighbor queries via the PaneHierarchy SystemParam.
fn main() {
    let mut config = DesktopConfig {
        title: ("ECS Primitive: Panes & Hierarchy").into(),
        width: 760,
        height: 520,
        startup_page: Some(&PANES_PAGE),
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
            PanesExamplePlugin,
        ))
        .run();
}

static PANES_PAGE: Page = Page {
    url: "app://primitive-panes/",
    component: PanesView,
    title: "Panes",
    permissions: &[
        PanesUiState::PERMISSION,
        PickPaneEvent::PERMISSION,
        StepNeighborEvent::PERMISSION,
        ToggleDirectionEvent::PERMISSION,
        AddPaneEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

struct PanesExamplePlugin;

impl Plugin for PanesExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            PanesUiState,
            (
                PickPaneEvent,
                StepNeighborEvent,
                ToggleDirectionEvent,
                AddPaneEvent,
            ),
        >::default())
            .insert_resource(PaneDemoState {
                active_pane: None,
                next_pane: 4,
            })
            .add_systems(Startup, seed_panes)
            .add_observer(on_pick_pane)
            .add_observer(on_step_neighbor)
            .add_observer(on_toggle_direction)
            .add_observer(on_add_pane)
            .add_systems(Update, (track_selection, publish_state).chain());
    }
}

#[component]
fn PanesView() -> Element {
    let binding = use_ui_state::<PanesUiState>();
    let state = binding.state.read().clone();
    let container_class = if state.direction == "Row" {
        "flex flex-row gap-3 min-h-48"
    } else {
        "flex flex-col gap-3"
    };
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-5",
            div { class: "space-y-1",
                h1 { class: "text-xl font-semibold tracking-tight", "LayoutPlugin — Pane Tree & Hierarchy" }
                p { class: "text-xs text-zinc-400",
                    "Click panes or navigate neighbors via PaneHierarchy::neighbor_in. Selection stamps LastActivatedAt on the active pane."
                }
            }
            div { class: "flex flex-wrap items-center gap-2",
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&StepNeighborEvent { forward: false });
                    },
                    "← Prev Neighbor"
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3.5 py-2 text-xs font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&StepNeighborEvent { forward: true });
                    },
                    "Next Neighbor →"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&ToggleDirectionEvent {});
                    },
                    "Direction: {state.direction}"
                }
                button {
                    class: "rounded-lg border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 px-3.5 py-2 text-xs font-medium text-zinc-200 cursor-pointer",
                    onclick: move |_| {
                        let _ = send_ui_event(&AddPaneEvent {});
                    },
                    "+ Add Pane"
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4",
                div { class: container_class,
                    for pane in state.panes {
                        div {
                            class: if pane.active {
                                "flex-1 rounded-lg border-2 border-blue-500 bg-blue-950/35 p-4 flex flex-col justify-between cursor-pointer"
                            } else {
                                "flex-1 rounded-lg border border-zinc-800 bg-zinc-950 hover:bg-zinc-900 p-4 flex flex-col justify-between cursor-pointer"
                            },
                            onclick: {
                                let id = pane.id.clone();
                                move |_| {
                                    let _ = send_ui_event(&PickPaneEvent { id: id.clone() });
                                }
                            },
                            div { class: "flex items-center justify-between gap-2",
                                span { class: "text-sm font-mono font-semibold text-zinc-100", "{pane.id}" }
                                if pane.active {
                                    span { class: "rounded-full bg-blue-600/30 border border-blue-500/50 px-2 py-0.5 text-[11px] font-medium text-blue-200",
                                        "Active"
                                    }
                                }
                            }
                            div { class: "mt-4 text-xs font-mono text-zinc-400",
                                if pane.has_activation {
                                    "LastActivatedAt: set"
                                } else {
                                    "LastActivatedAt: none"
                                }
                            }
                        }
                    }
                }
            }
            div { class: "rounded-lg border border-zinc-800 bg-zinc-900 p-4 grid grid-cols-3 gap-4 text-xs",
                div {
                    div { class: "text-zinc-400", "Active Pane" }
                    div { class: "font-mono text-zinc-100 mt-1", "{state.active_id}" }
                }
                div {
                    div { class: "text-zinc-400", "Prev Neighbor" }
                    div { class: "font-mono text-emerald-300 mt-1", "{state.prev_neighbor}" }
                }
                div {
                    div { class: "text-zinc-400", "Next Neighbor" }
                    div { class: "font-mono text-emerald-300 mt-1", "{state.next_neighbor}" }
                }
            }
        }
    }
}

fn seed_panes(mut commands: Commands, mut select: MessageWriter<PaneSelectRequest>) {
    let terminal = commands
        .spawn((Pane, PaneId("terminal".into()), PaneOrder(2)))
        .id();
    let root = commands
        .spawn((
            WorkspaceRoot,
            Name::new("Workspace"),
            children![(
                RootSplit,
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                Children::spawn((
                    Spawn((Pane, PaneId("editor".into()), PaneOrder(1))),
                    WithOneRelated(terminal),
                    Spawn((Pane, PaneId("preview".into()), PaneOrder(3))),
                )),
            )],
        ))
        .id();
    select.write(PaneSelectRequest {
        root,
        pane: terminal,
    });
}

fn on_pick_pane(
    trigger: On<UiEvent<PickPaneEvent>>,
    roots: Query<Entity, With<WorkspaceRoot>>,
    panes: Query<(Entity, &PaneId), With<Pane>>,
    mut select: MessageWriter<PaneSelectRequest>,
) {
    let Ok(root) = roots.single() else {
        return;
    };
    let wanted = &trigger.event().id;
    if let Some((pane, _)) = panes.iter().find(|(_, id)| &id.0 == wanted) {
        select.write(PaneSelectRequest { root, pane });
    }
}

// Resolves directional adjacency using PaneHierarchy::neighbor_in and selects that neighbor.
fn on_step_neighbor(
    trigger: On<UiEvent<StepNeighborEvent>>,
    roots: Query<Entity, With<WorkspaceRoot>>,
    splits: Query<&PaneSplit, With<RootSplit>>,
    demo: Res<PaneDemoState>,
    hierarchy: PaneHierarchy,
    mut select: MessageWriter<PaneSelectRequest>,
) {
    let (Ok(root), Ok(split), Some(active)) = (roots.single(), splits.single(), demo.active_pane)
    else {
        return;
    };
    if let Some(neighbor) =
        hierarchy.neighbor_in(root, active, split.direction, trigger.event().forward)
    {
        select.write(PaneSelectRequest {
            root,
            pane: neighbor,
        });
    }
}

fn on_toggle_direction(
    _trigger: On<UiEvent<ToggleDirectionEvent>>,
    mut splits: Query<&mut PaneSplit, With<RootSplit>>,
) {
    if let Ok(mut split) = splits.single_mut() {
        split.direction = match split.direction {
            PaneSplitDirection::Row => PaneSplitDirection::Column,
            PaneSplitDirection::Column => PaneSplitDirection::Row,
        };
    }
}

fn on_add_pane(
    _trigger: On<UiEvent<AddPaneEvent>>,
    splits: Query<Entity, With<RootSplit>>,
    mut demo: ResMut<PaneDemoState>,
    mut commands: Commands,
) {
    let Ok(split) = splits.single() else {
        return;
    };
    let index = demo.next_pane;
    demo.next_pane += 1;
    commands.spawn((
        Pane,
        PaneId(format!("pane-{index}")),
        PaneOrder(index),
        ChildOf(split),
    ));
}

fn track_selection(
    mut changes: MessageReader<PaneSelectionChanged>,
    mut demo: ResMut<PaneDemoState>,
) {
    for change in changes.read() {
        demo.active_pane = Some(change.pane);
    }
}

fn publish_state(
    roots: Query<Entity, With<WorkspaceRoot>>,
    splits: Query<&PaneSplit, With<RootSplit>>,
    panes: Query<(Entity, &PaneId, &PaneOrder, Option<&LastActivatedAt>), With<Pane>>,
    demo: Res<PaneDemoState>,
    hierarchy: PaneHierarchy,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<PanesUiState>,
) {
    let (Ok(root), Ok(split)) = (roots.single(), splits.single()) else {
        return;
    };
    let mut ordered: Vec<(u32, PaneRow)> = panes
        .iter()
        .map(|(entity, id, order, activated)| {
            (
                order.0,
                PaneRow {
                    id: id.0.clone(),
                    active: demo.active_pane == Some(entity),
                    has_activation: activated.is_some(),
                },
            )
        })
        .collect();
    ordered.sort_by_key(|(order, _)| *order);
    let rows: Vec<PaneRow> = ordered.into_iter().map(|(_, row)| row).collect();

    let lookup = |entity: Option<Entity>| -> String {
        entity
            .and_then(|target| panes.get(target).ok().map(|(_, id, _, _)| id.0.clone()))
            .unwrap_or_else(|| "none".into())
    };
    let prev_neighbor = demo
        .active_pane
        .and_then(|active| hierarchy.neighbor_in(root, active, split.direction, false));
    let next_neighbor = demo
        .active_pane
        .and_then(|active| hierarchy.neighbor_in(root, active, split.direction, true));

    writer.sync_all(
        pages,
        &PanesUiState {
            direction: match split.direction {
                PaneSplitDirection::Row => "Row".into(),
                PaneSplitDirection::Column => "Column".into(),
            },
            active_id: lookup(demo.active_pane),
            prev_neighbor: lookup(prev_neighbor),
            next_neighbor: lookup(next_neighbor),
            panes: rows,
        },
    );
}

#[derive(Component)]
struct WorkspaceRoot;

#[derive(Component)]
struct RootSplit;

#[derive(Component)]
struct PaneOrder(u32);

#[derive(Resource)]
struct PaneDemoState {
    active_pane: Option<Entity>,
    next_pane: u32,
}

#[contract(Default, Eq)]
struct PaneRow {
    id: String,
    active: bool,
    has_activation: bool,
}

#[ui_state(Default, Eq)]
struct PanesUiState {
    direction: String,
    active_id: String,
    prev_neighbor: String,
    next_neighbor: String,
    panes: Vec<PaneRow>,
}

#[ui_event(Eq)]
struct PickPaneEvent {
    id: String,
}

#[ui_event(Eq)]
struct StepNeighborEvent {
    forward: bool,
}

#[ui_event(Eq)]
struct ToggleDirectionEvent {}

#[ui_event(Eq)]
struct AddPaneEvent {}
