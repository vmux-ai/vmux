use std::collections::HashMap;

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use vmux_ecs::Active;
use vmux_layout::{
    CloseOverlay, DismissOutsideOverlay, DismissTopOverlay, LayoutPlugin, MoveOverlay, OpenOverlay,
    Overlay, OverlayAlign, OverlayBehavior, OverlayBounds, OverlayEdge, OverlayId, OverlayInset,
    OverlayLayer, OverlayOpen, OverlayPlacement, OverlaySize, OverlayViewport, Pane, PaneId,
    ResizeOverlay, ResizeSidePanel, SelectWorkspaceStack, SelectWorkspaceTab, SetSidePanelMode,
    SetSidePanelOpen, SidePanel, SidePanelEdge, SidePanelMode, SidePanelOpen, SidePanelSize,
    TogglePaneZoom, ToggleSidePanel, ViewportAnchor, WorkspaceStack, WorkspaceStackId,
    WorkspaceTab, WorkspaceTabId, WorkspaceZoomed,
};
use vmux_test::TestCorePlugins;

use super::invariants::assert_all_core_invariants;
use super::{SplitMix64, TraceCtx};

pub fn random_overlay_placement(rng: &mut SplitMix64, targets: &[Entity]) -> OverlayPlacement {
    let anchors = [
        ViewportAnchor::Center,
        ViewportAnchor::Top,
        ViewportAnchor::Bottom,
        ViewportAnchor::Left,
        ViewportAnchor::Right,
        ViewportAnchor::TopLeft,
        ViewportAnchor::TopRight,
        ViewportAnchor::BottomLeft,
        ViewportAnchor::BottomRight,
    ];
    let anchor = anchors[rng.next_usize(anchors.len())];
    match rng.next_usize(3) {
        0 => OverlayPlacement::Viewport {
            anchor,
            inset: OverlayInset {
                x: rng.next_f32(-20.0, 64.0),
                y: rng.next_f32(-20.0, 64.0),
            },
        },
        1 => OverlayPlacement::At {
            x: rng.next_f32(-100.0, 1800.0),
            y: rng.next_f32(-100.0, 1200.0),
            anchor,
        },
        _ => {
            let edges = [
                OverlayEdge::Top,
                OverlayEdge::Bottom,
                OverlayEdge::Left,
                OverlayEdge::Right,
            ];
            let aligns = [OverlayAlign::Start, OverlayAlign::Center, OverlayAlign::End];
            let target = if !targets.is_empty() {
                targets[rng.next_usize(targets.len())]
            } else {
                Entity::PLACEHOLDER
            };
            OverlayPlacement::Anchored {
                target,
                edge: edges[rng.next_usize(edges.len())],
                align: aligns[rng.next_usize(aligns.len())],
                offset: OverlayInset {
                    x: rng.next_f32(-16.0, 16.0),
                    y: rng.next_f32(-16.0, 16.0),
                },
            }
        }
    }
}

#[test]
fn overlay_focus_restoration_and_layering_invariants_across_randomized_traces() {
    for seed in 10_001_u64..=10_300 {
        let mut rng = SplitMix64::new(seed);
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, LayoutPlugin { runtime: false }));
        let root = app
            .world_mut()
            .spawn(OverlayViewport {
                width: rng.next_f32(640.0, 1440.0),
                height: rng.next_f32(480.0, 960.0),
            })
            .id();
        let triggers: Vec<Entity> = (0..4)
            .map(|i| {
                app.world_mut()
                    .spawn((
                        Name::new(format!("trigger-{i}")),
                        OverlayBounds {
                            x: rng.next_f32(0.0, 500.0),
                            y: rng.next_f32(0.0, 350.0),
                            width: rng.next_f32(40.0, 140.0),
                            height: rng.next_f32(24.0, 64.0),
                        },
                        ChildOf(root),
                    ))
                    .id()
            })
            .collect();
        let overlays: Vec<Entity> = (0..4)
            .map(|i| {
                app.world_mut()
                    .spawn((
                        Overlay,
                        OverlayId(format!("modal-{i}")),
                        OverlayOpen(false),
                        OverlayPlacement::default(),
                        OverlaySize {
                            width: rng.next_f32(160.0, 420.0),
                            height: rng.next_f32(100.0, 280.0),
                        },
                        OverlayBehavior {
                            blocking: rng.next_bool(),
                            dismiss_on_outside: rng.next_bool(),
                            dismiss_on_escape: rng.next_bool(),
                            restore_focus: rng.next_bool(),
                        },
                        ChildOf(root),
                    ))
                    .id()
            })
            .collect();
        app.update();

        let mut ctx = TraceCtx::new(seed);
        for step in 0..35 {
            match rng.next_usize(6) {
                0 => {
                    let overlay = overlays[rng.next_usize(overlays.len())];
                    let prev = if rng.next_bool() {
                        Some(triggers[rng.next_usize(triggers.len())])
                    } else {
                        Some(overlays[rng.next_usize(overlays.len())])
                    };
                    app.world_mut().write_message(OpenOverlay {
                        overlay,
                        previous_focus: prev,
                    });
                    ctx.record(step, format!("open({overlay:?}, prev={prev:?})"));
                }
                1 => {
                    let overlay = overlays[rng.next_usize(overlays.len())];
                    app.world_mut().write_message(CloseOverlay { overlay });
                    ctx.record(step, format!("close({overlay:?})"));
                }
                2 => {
                    let top_before = overlays
                        .iter()
                        .copied()
                        .filter(|&e| app.world().get::<OverlayOpen>(e).is_some_and(|o| o.0))
                        .max_by_key(|&e| {
                            app.world()
                                .get::<OverlayLayer>(e)
                                .map_or(0, |layer| layer.0)
                        });
                    app.world_mut().write_message(DismissTopOverlay);
                    app.update();
                    ctx.record(step, format!("dismiss_top(before={top_before:?})"));
                    if let Some(top) = top_before {
                        let dismissible = app
                            .world()
                            .get::<OverlayBehavior>(top)
                            .copied()
                            .unwrap_or_default()
                            .dismiss_on_escape;
                        let still_open = app.world().get::<OverlayOpen>(top).unwrap().0;
                        ctx.check(
                            still_open == !dismissible,
                            format!("DismissTopOverlay violated dismiss_on_escape={dismissible}"),
                        );
                    }
                    assert_all_core_invariants(app.world_mut(), &[root], &ctx);
                    continue;
                }
                3 => {
                    let top_before = overlays
                        .iter()
                        .copied()
                        .filter(|&e| app.world().get::<OverlayOpen>(e).is_some_and(|o| o.0))
                        .max_by_key(|&e| {
                            app.world()
                                .get::<OverlayLayer>(e)
                                .map_or(0, |layer| layer.0)
                        });
                    let (point, clicked_inside) = if let Some(top) = top_before
                        && let Some(bounds) = app.world().get::<OverlayBounds>(top).copied()
                        && rng.next_bool()
                    {
                        (
                            Vec2::new(
                                bounds.x + bounds.width * 0.5,
                                bounds.y + bounds.height * 0.5,
                            ),
                            true,
                        )
                    } else {
                        (Vec2::new(-10.0, -10.0), false)
                    };
                    app.world_mut()
                        .write_message(DismissOutsideOverlay { point });
                    app.update();
                    ctx.record(step, format!("dismiss_outside({point:?})"));
                    if let Some(top) = top_before {
                        let dismissible = app
                            .world()
                            .get::<OverlayBehavior>(top)
                            .copied()
                            .unwrap_or_default()
                            .dismiss_on_outside;
                        let expected_open = clicked_inside || !dismissible;
                        let actual_open = app.world().get::<OverlayOpen>(top).unwrap().0;
                        ctx.check(
                            actual_open == expected_open,
                            format!(
                                "DismissOutsideOverlay(inside={clicked_inside}, dismissible={dismissible}) expected {expected_open}, got {actual_open}"
                            ),
                        );
                    }
                    assert_all_core_invariants(app.world_mut(), &[root], &ctx);
                    continue;
                }
                4 => {
                    let overlay = overlays[rng.next_usize(overlays.len())];
                    let placement = random_overlay_placement(&mut rng, &triggers);
                    app.world_mut()
                        .write_message(MoveOverlay { overlay, placement });
                    ctx.record(step, format!("move({overlay:?})"));
                }
                _ => {
                    let overlay = overlays[rng.next_usize(overlays.len())];
                    let width = rng.next_f32(-50.0, 2200.0);
                    let height = rng.next_f32(-50.0, 1500.0);
                    app.world_mut().write_message(ResizeOverlay {
                        overlay,
                        width,
                        height,
                    });
                    ctx.record(step, format!("resize({overlay:?}, {width:.1}x{height:.1})"));
                }
            }
            app.update();
            assert_all_core_invariants(app.world_mut(), &[root], &ctx);
        }
    }
}

#[test]
fn side_panel_and_workspace_selection_invariants_across_randomized_traces() {
    for seed in 20_001_u64..=20_250 {
        let mut rng = SplitMix64::new(seed);
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, LayoutPlugin { runtime: false }));
        let mut roots = Vec::new();
        let mut panels = Vec::new();
        let mut tabs_by_root: HashMap<Entity, Vec<Entity>> = HashMap::new();
        let mut stacks_by_pane: HashMap<Entity, Vec<Entity>> = HashMap::new();
        let mut panes = Vec::new();

        for r in 0..2 {
            let root = app.world_mut().spawn(Name::new(format!("ws-{r}"))).id();
            roots.push(root);
            for edge in [
                SidePanelEdge::Left,
                SidePanelEdge::Right,
                SidePanelEdge::Bottom,
            ] {
                let min = rng.next_f32(100.0, 220.0);
                let max = rng.next_f32(300.0, 620.0);
                let panel = app
                    .world_mut()
                    .spawn((
                        SidePanel,
                        edge,
                        SidePanelMode::Docked,
                        SidePanelOpen(false),
                        SidePanelSize {
                            current: min,
                            min,
                            max,
                        },
                        ChildOf(root),
                    ))
                    .id();
                panels.push(panel);
            }
            let mut root_tabs = Vec::new();
            for t in 0..3 {
                let mut cmd = app.world_mut().spawn((
                    WorkspaceTab,
                    WorkspaceTabId(format!("ws-{r}-tab-{t}")),
                    ChildOf(root),
                ));
                if t == 0 {
                    cmd.insert(Active);
                }
                let tab = cmd.id();
                root_tabs.push(tab);
                let pane = app
                    .world_mut()
                    .spawn((Pane, PaneId(format!("p-{r}-{t}")), ChildOf(tab)))
                    .id();
                panes.push(pane);
                let mut pane_stacks = Vec::new();
                for s in 0..3 {
                    let mut scmd = app.world_mut().spawn((
                        WorkspaceStack,
                        WorkspaceStackId(format!("s-{r}-{t}-{s}")),
                        ChildOf(pane),
                    ));
                    if s == 0 {
                        scmd.insert(Active);
                    }
                    pane_stacks.push(scmd.id());
                }
                stacks_by_pane.insert(pane, pane_stacks);
            }
            tabs_by_root.insert(root, root_tabs);
        }
        app.update();

        let mut ctx = TraceCtx::new(seed);
        for step in 0..35 {
            match rng.next_usize(7) {
                0 => {
                    let panel = panels[rng.next_usize(panels.len())];
                    let before = app.world().get::<SidePanelOpen>(panel).unwrap().0;
                    app.world_mut().write_message(ToggleSidePanel { panel });
                    app.update();
                    ctx.record(step, format!("toggle_panel({panel:?})"));
                    ctx.check(
                        app.world().get::<SidePanelOpen>(panel).unwrap().0 == !before,
                        "ToggleSidePanel failed to flip open",
                    );
                }
                1 => {
                    let panel = panels[rng.next_usize(panels.len())];
                    let open = rng.next_bool();
                    app.world_mut()
                        .write_message(SetSidePanelOpen { panel, open });
                    app.update();
                    ctx.record(step, format!("set_panel_open({panel:?}, {open})"));
                    ctx.check(
                        app.world().get::<SidePanelOpen>(panel).unwrap().0 == open,
                        "SetSidePanelOpen mismatch",
                    );
                }
                2 => {
                    let panel = panels[rng.next_usize(panels.len())];
                    let requested = rng.next_f32(-200.0, 1200.0);
                    let spec = *app.world().get::<SidePanelSize>(panel).unwrap();
                    app.world_mut().write_message(ResizeSidePanel {
                        panel,
                        size: requested,
                    });
                    app.update();
                    let expected =
                        requested.clamp(spec.min.max(0.0), spec.max.max(spec.min.max(0.0)));
                    let actual = app.world().get::<SidePanelSize>(panel).unwrap().current;
                    ctx.record(step, format!("resize_panel({panel:?}, {requested:.1})"));
                    ctx.check(
                        (actual - expected).abs() <= 0.01,
                        format!("ResizeSidePanel expected {expected}, got {actual}"),
                    );
                }
                3 => {
                    let panel = panels[rng.next_usize(panels.len())];
                    let mode = if rng.next_bool() {
                        SidePanelMode::Docked
                    } else {
                        SidePanelMode::Overlay
                    };
                    app.world_mut()
                        .write_message(SetSidePanelMode { panel, mode });
                    app.update();
                    ctx.record(step, format!("set_panel_mode({panel:?}, {mode:?})"));
                    ctx.check(
                        *app.world().get::<SidePanelMode>(panel).unwrap() == mode,
                        "SetSidePanelMode mismatch",
                    );
                }
                4 => {
                    let root = roots[rng.next_usize(roots.len())];
                    let list = &tabs_by_root[&root];
                    let tab = list[rng.next_usize(list.len())];
                    app.world_mut()
                        .write_message(SelectWorkspaceTab { root, tab });
                    app.update();
                    ctx.record(step, format!("select_tab({root:?}, {tab:?})"));
                    ctx.check(
                        app.world().get::<Active>(tab).is_some(),
                        "selected tab missing Active",
                    );
                }
                5 => {
                    let pane = panes[rng.next_usize(panes.len())];
                    let list = &stacks_by_pane[&pane];
                    let stack = list[rng.next_usize(list.len())];
                    app.world_mut()
                        .write_message(SelectWorkspaceStack { pane, stack });
                    app.update();
                    ctx.record(step, format!("select_stack({pane:?}, {stack:?})"));
                    ctx.check(
                        app.world().get::<Active>(stack).is_some(),
                        "selected stack missing Active",
                    );
                }
                _ => {
                    let pane = panes[rng.next_usize(panes.len())];
                    let before = app
                        .world()
                        .get::<WorkspaceZoomed>(pane)
                        .is_some_and(|z| z.0);
                    app.world_mut().write_message(TogglePaneZoom { pane });
                    app.update();
                    let after = app
                        .world()
                        .get::<WorkspaceZoomed>(pane)
                        .is_some_and(|z| z.0);
                    ctx.record(step, format!("toggle_zoom({pane:?})"));
                    ctx.check(after == !before, "TogglePaneZoom failed to flip");
                }
            }
            assert_all_core_invariants(app.world_mut(), &roots, &ctx);
        }
    }
}
