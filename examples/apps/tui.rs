use std::fmt::Write as _;

use bevy_app::Last;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use vmux_app::flex::{Direction, LogicalComputedNode, Val};
use vmux_app::prelude::*;
use vmux_sdk::MinimalPlugins;
use vmux_tui::prelude::*;

fn main() {
    // Launch a terminal workspace driven by ECS flex layout and pane selection.
    let mut config = TuiHostConfig {
        title: "Vmux TUI Workspace".to_owned(),
        cols: 80,
        rows: 18,
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
        config.color = false;
    }
    App::new()
        .add_plugins((
            MinimalPlugins,
            FlexPlugin,
            LayoutPlugin,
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
                flex_direction: Direction::Row,
                ..Default::default()
            },
            Viewport(viewport),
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
    let ordered: Vec<Entity> = children.iter().filter(|e| panes.contains(*e)).collect();
    if ordered.is_empty() {
        return;
    }
    let root = workspace.layout_root;
    let current = workspace
        .active_pane
        .and_then(|active| ordered.iter().position(|e| *e == active))
        .unwrap_or(0);

    for mouse in mice.read() {
        if !(mouse.pressed && mouse.button == 0) {
            continue;
        }
        for (pane, data) in &panes {
            let r = data.rect;
            if (r.x..r.x.saturating_add(r.w)).contains(&mouse.col)
                && (r.y..r.y.saturating_add(r.h)).contains(&mouse.row)
            {
                select.write(PaneSelectRequest { root, pane });
            }
        }
    }

    for key in keys.read() {
        if key.alt {
            continue;
        }
        match (key.code, key.ch, key.ctrl) {
            (TuiKeyCode::Esc, _, false)
            | (TuiKeyCode::Char, Some('q'), false)
            | (TuiKeyCode::Char, Some('c'), true) => {
                exits.write(AppExit::Success);
                return;
            }
            (TuiKeyCode::Right | TuiKeyCode::Tab, _, false)
            | (TuiKeyCode::Char, Some('l'), false) => {
                let pane = ordered[(current + 1) % ordered.len()];
                select.write(PaneSelectRequest { root, pane });
            }
            (TuiKeyCode::Left, _, false) | (TuiKeyCode::Char, Some('h'), false) => {
                let pane = ordered[(current + ordered.len() - 1) % ordered.len()];
                select.write(PaneSelectRequest { root, pane });
            }
            (TuiKeyCode::Char, Some('t'), false) => {
                for mut screen in &mut screens {
                    screen.theme = screen.theme + 1;
                    screen.full_clear = true;
                }
            }
            (TuiKeyCode::Char, Some('s'), false) => {
                let id = workspace.next_id;
                workspace.next_id += 1;
                let node = commands
                    .spawn((TuiPane::flex_node(), ChildOf(workspace.flex_row)))
                    .id();
                let lines = vec![
                    "Live ECS pane".into(),
                    "Managed by LayoutPlugin + FlexPlugin".into(),
                ];
                let pane = commands
                    .spawn((
                        Pane,
                        PaneId(format!("pane-{id}")),
                        TuiPane::new(format!("Pane {id}"), lines, node),
                        ChildOf(split),
                    ))
                    .id();
                select.write(PaneSelectRequest { root, pane });
            }
            (TuiKeyCode::Char, Some('x'), false) if ordered.len() > 1 => {
                let target = ordered[current];
                if let Ok((_, data)) = panes.get(target) {
                    commands.entity(data.flex_node).despawn();
                }
                commands.entity(target).despawn();
                let pane = ordered[if current == 0 { 1 } else { current - 1 }];
                select.write(PaneSelectRequest { root, pane });
            }
            _ => {}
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
    let theme = Theme::from(*screen);
    let full = TuiRect::from(*screen);
    let header_h = 1u16.min(full.h);
    let header_rect = TuiRect {
        x: full.x,
        y: full.y,
        w: full.w,
        h: header_h,
    };
    let rest_h = full.h.saturating_sub(header_h);
    let body_h = rest_h.saturating_sub(1);
    let body_rect = TuiRect {
        x: full.x,
        y: full.y.saturating_add(header_h),
        w: full.w,
        h: body_h,
    };
    let footer_rect = TuiRect {
        x: full.x,
        y: body_rect.y.saturating_add(body_h),
        w: full.w,
        h: rest_h.saturating_sub(body_h),
    };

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
        pane.rect = TuiRect { x: x0, y: y0, w, h };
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
            left: &format!(
                " {} · Vmux TUI Framework",
                String::from(vmux_tui::AnsiPrimary(theme, "●"))
            ),
            right: &format!("theme: {} ", screen.theme.as_ref()),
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
