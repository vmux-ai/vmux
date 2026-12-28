use std::fmt::Write as _;

use bevy_app::Last;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use vmux_app::flex::{FlexDirection, LogicalComputedNode, Val};
use vmux_app::prelude::*;
use vmux_sdk::MinimalPlugins;
use vmux_tui::prelude::*;

fn main() {
    // Launch a terminal workspace driven by ECS flex layout and pane selection.
    let mut config = TuiHostConfig::new("Vmux TUI Workspace").size(80, 18);
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config = config.headless().color(false);
    }
    App::new()
        .add_plugins((
            MinimalPlugins,
            FlexPlugin,
            LayoutPlugin::default(),
            TuiHostPlugin::new(config),
            WorkspacePlugin,
        ))
        .run();
}

// Wires workspace setup, keyboard/mouse input, selection sync, and TUI rendering.
struct WorkspacePlugin;

impl Plugin for WorkspacePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_workspace)
            .add_systems(
                Update,
                (
                    sync_viewport,
                    handle_input.before(PaneSet::Select),
                    track_selection.in_set(PaneSet::AfterSelect),
                ),
            )
            .add_systems(
                Last,
                (render_workspace, print_headless_snapshot)
                    .chain()
                    .in_set(TuiFrameSet::Render),
            );
    }
}

// Seeds the flex viewport and two initial split panes (Editor and Terminal).
fn setup_workspace(config: Single<&TuiHostConfig>, mut commands: Commands) {
    let body_h = config.rows.saturating_sub(2).max(4);
    let viewport = commands
        .spawn(LayoutContext {
            physical_size: Vec2::new(f32::from(config.cols), f32::from(body_h)),
            scale_factor: 1.0,
        })
        .id();
    let editor_node = commands.spawn(TuiPane::flex_node()).id();
    let terminal_node = commands.spawn(TuiPane::flex_node()).id();
    let flex_row = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Row,
                ..Default::default()
            },
            FlexViewport(viewport),
            Children::spawn(WithRelated::new([editor_node, terminal_node])),
        ))
        .id();
    let editor = commands
        .spawn((
            Pane,
            PaneId("editor".into()),
            TuiPane::new(
                "Editor",
                vec![
                    "App::new()".into(),
                    "  .add_plugins((".into(),
                    "    MinimalPlugins,".into(),
                    "    FlexPlugin,".into(),
                    "    LayoutPlugin,".into(),
                    "    TuiHostPlugin::default(),".into(),
                    "  ))".into(),
                    "  .run();".into(),
                ],
                editor_node,
            ),
        ))
        .id();
    let layout_root = commands
        .spawn((
            Name::new("TUI Workspace"),
            children![(
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                Children::spawn((
                    WithOneRelated(editor),
                    Spawn((
                        Pane,
                        PaneId("terminal".into()),
                        TuiPane::new(
                            "Terminal",
                            vec![
                                "$ cargo run -p vmux_examples --example tui".into(),
                                "ECS TUI framework ready".into(),
                                "Press s to split, t for theme, click to focus".into(),
                            ],
                            terminal_node,
                        ),
                    )),
                )),
            )],
        ))
        .id();

    commands.spawn(TuiWorkspace {
        layout_root,
        viewport,
        flex_row,
        active_pane: Some(editor),
        next_id: 1,
    });
    commands.write_message(PaneSelectRequest {
        root: layout_root,
        pane: editor,
    });
}

fn sync_viewport(
    mut resizes: MessageReader<TuiResizeEvent>,
    workspaces: Query<&TuiWorkspace>,
    mut contexts: Query<&mut LayoutContext>,
) {
    let Some(last) = resizes.read().last().copied() else {
        return;
    };
    let Ok(workspace) = workspaces.single() else {
        return;
    };
    if let Ok(mut ctx) = contexts.get_mut(workspace.viewport) {
        let body_h = last.rows.saturating_sub(2).max(4);
        ctx.physical_size = Vec2::new(f32::from(last.cols), f32::from(body_h));
    }
}

// Handles focus navigation, pane splitting/closing, theme cycling, and quit keys.
#[allow(clippy::too_many_arguments)]
fn handle_input(
    mut keys: MessageReader<TuiKeyEvent>,
    mut mice: MessageReader<TuiMouseEvent>,
    mut screens: Query<&mut TuiScreen>,
    mut workspaces: Query<&mut TuiWorkspace>,
    splits: Query<(Entity, &Children), With<PaneSplit>>,
    panes: Query<(Entity, &TuiPane)>,
    mut select: MessageWriter<PaneSelectRequest>,
    mut exits: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    let Ok(mut workspace) = workspaces.single_mut() else {
        return;
    };
    let Ok((split, children)) = splits.single() else {
        return;
    };
    let ordered: Vec<Entity> = children
        .iter()
        .filter(|entity| panes.contains(*entity))
        .collect();
    if ordered.is_empty() {
        return;
    }
    let current = workspace
        .active_pane
        .and_then(|active| ordered.iter().position(|entity| *entity == active))
        .unwrap_or(0);

    for mouse in mice.read() {
        if !TuiMouseOps(*mouse).is_left_click() {
            continue;
        }
        for (entity, pane) in &panes {
            if pane.rect.contains(mouse.col, mouse.row) {
                select.write(PaneSelectRequest {
                    root: workspace.layout_root,
                    pane: entity,
                });
            }
        }
    }

    for key in keys.read() {
        let key = TuiKeyOps(*key);
        if key.is_char('q') || key.is_key(TuiKeyCode::Esc) || key.is_ctrl('c') {
            exits.write(AppExit::Success);
            return;
        }
        if key.is_char('l') || key.is_key(TuiKeyCode::Right) || key.is_key(TuiKeyCode::Tab) {
            let next = (current + 1) % ordered.len();
            select.write(PaneSelectRequest {
                root: workspace.layout_root,
                pane: ordered[next],
            });
        } else if key.is_char('h') || key.is_key(TuiKeyCode::Left) {
            let prev = (current + ordered.len() - 1) % ordered.len();
            select.write(PaneSelectRequest {
                root: workspace.layout_root,
                pane: ordered[prev],
            });
        } else if key.is_char('t') {
            for mut screen in &mut screens {
                screen.theme = screen.theme.next();
                screen.full_clear = true;
            }
        } else if key.is_char('s') {
            let id = workspace.next_id;
            workspace.next_id += 1;
            let flex_node = commands
                .spawn((TuiPane::flex_node(), ChildOf(workspace.flex_row)))
                .id();
            let created = commands
                .spawn((
                    Pane,
                    PaneId(format!("pane-{id}")),
                    TuiPane::new(
                        format!("Pane {id}"),
                        vec![
                            "Live ECS pane".into(),
                            "Managed by LayoutPlugin + FlexPlugin".into(),
                        ],
                        flex_node,
                    ),
                    ChildOf(split),
                ))
                .id();
            select.write(PaneSelectRequest {
                root: workspace.layout_root,
                pane: created,
            });
        } else if key.is_char('x') && ordered.len() > 1 {
            let target = ordered[current];
            if let Ok((_, pane)) = panes.get(target) {
                commands.entity(pane.flex_node).despawn();
            }
            commands.entity(target).despawn();
            let next = if current == 0 { 1 } else { current - 1 };
            select.write(PaneSelectRequest {
                root: workspace.layout_root,
                pane: ordered[next],
            });
        }
    }
}

fn track_selection(
    mut changes: MessageReader<PaneSelectionChanged>,
    mut workspaces: Query<&mut TuiWorkspace>,
) {
    let Ok(mut workspace) = workspaces.single_mut() else {
        return;
    };
    for change in changes.read() {
        if change.root == workspace.layout_root {
            workspace.active_pane = Some(change.pane);
        }
    }
}

// Projects computed flex rectangles onto the terminal screen buffer.
fn render_workspace(
    workspaces: Query<&TuiWorkspace>,
    mut screens: Query<(&TuiScreen, &mut TuiFrame)>,
    mut panes: Query<(Entity, &mut TuiPane)>,
    computed: Query<&ComputedNode>,
) {
    let Ok(workspace) = workspaces.single() else {
        return;
    };
    let Ok((screen, mut frame)) = screens.single_mut() else {
        return;
    };
    let theme = TuiScreenOps(*screen).theme();
    let full = TuiScreenOps(*screen).rect();
    let (header_rect, rest) = full.split_horizontal(1);
    let body_h = rest.h.saturating_sub(1);
    let (body_rect, footer_rect) = rest.split_horizontal(body_h);

    frame.content.clear();
    frame.content.push_str("\x1b[?25l\x1b[0m");
    frame.dirty = false;
    let mut active_title = String::from("none");
    let mut count = 0usize;
    for (idx, (entity, mut pane)) in panes.iter_mut().enumerate() {
        count += 1;
        let Ok(node) = computed.get(pane.flex_node) else {
            continue;
        };
        let logical = LogicalComputedNode::from(node).0;
        let x0 = body_rect
            .x
            .saturating_add((logical.center.x - logical.size.x / 2.0).round().max(0.0) as u16);
        let y0 = body_rect
            .y
            .saturating_add((logical.center.y - logical.size.y / 2.0).round().max(0.0) as u16);
        let max_w = body_rect.x.saturating_add(body_rect.w).saturating_sub(x0);
        let max_h = body_rect.y.saturating_add(body_rect.h).saturating_sub(y0);
        let w = (logical.size.x.round().max(4.0) as u16).min(max_w);
        let h = (logical.size.y.round().max(3.0) as u16).min(max_h);
        pane.rect = TuiRect::new(x0, y0, w, h);
        let focused = workspace.active_pane == Some(entity);
        if focused {
            active_title.clone_from(&pane.title);
        }
        let badge = (idx + 1).to_string();
        let _ = write!(
            frame.content,
            "{}",
            TuiBoxDraw {
                rect: pane.rect,
                title: &pane.title,
                badge: &badge,
                focused,
                lines: &pane.lines,
                theme,
            }
        );
    }

    let _ = write!(
        frame.content,
        "{}",
        TuiBarDraw {
            rect: header_rect,
            left: &format!(" {} · Vmux TUI Framework", theme.primary("●")),
            right: &format!("theme: {} ", screen.theme.id()),
            theme,
        }
    );
    let _ = write!(
        frame.content,
        "{}",
        TuiBarDraw {
            rect: footer_rect,
            left: &format!(
                " active: {active_title} · h/l focus · s split · x close · t theme · q quit"
            ),
            right: &format!(" {count} panes "),
            theme,
        }
    );
    frame.dirty = true;
}

fn print_headless_snapshot(
    config: Single<&TuiHostConfig>,
    screens: Query<(Entity, &TuiScreen, &TuiFrame), Without<SnapshotPrinted>>,
    mut commands: Commands,
) {
    if !config.headless {
        return;
    }
    for (entity, screen, frame) in &screens {
        if frame.dirty {
            println!(
                "{}",
                String::from(TuiFrameSnapshot {
                    frame,
                    cols: screen.cols,
                    rows: screen.rows,
                })
            );
            commands.entity(entity).insert(SnapshotPrinted);
        }
    }
}

#[derive(Component)]
struct TuiWorkspace {
    layout_root: Entity,
    viewport: Entity,
    flex_row: Entity,
    active_pane: Option<Entity>,
    next_id: usize,
}

#[derive(Component)]
struct TuiPane {
    title: String,
    lines: Vec<String>,
    flex_node: Entity,
    rect: TuiRect,
}

impl TuiPane {
    fn new(title: impl Into<String>, lines: Vec<String>, flex_node: Entity) -> Self {
        Self {
            title: title.into(),
            lines,
            flex_node,
            rect: TuiRect::default(),
        }
    }

    fn flex_node() -> Node {
        Node {
            flex_grow: 1.0,
            height: Val::Percent(100.0),
            ..Default::default()
        }
    }
}

#[derive(Component)]
struct SnapshotPrinted;
