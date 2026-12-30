use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use vmux_ecs::Active;
use vmux_layout::{
    ActivateExternalSurface, CloseExternalSurfacePane, CloseOverlay, DismissOutsideOverlay,
    DismissTopOverlay, ExternalAppId, ExternalSurfaceBounds, ExternalSurfaceId,
    ExternalSurfaceKind, ExternalSurfacePane, ExternalSurfaceState, FullscreenSurfaceRequest,
    LayoutPlugin, MapExternalSurface, MoveOverlay, OpenOverlay, Overlay, OverlayBehavior,
    OverlayId, OverlayOpen, OverlayPlacement, OverlaySize, OverlayViewport, Pane, PaneId, PaneSize,
    PaneSplit, PaneSplitDirection, ResizeOverlay, ResizeSidePanel, SelectRequest,
    SelectWorkspaceStack, SelectWorkspaceTab, SetSidePanelMode, SetSidePanelOpen, SidePanel,
    SidePanelEdge, SidePanelMode, SidePanelOpen, SidePanelSize, TogglePaneZoom, ToggleSidePanel,
    UnmapExternalSurface, UpdateExternalSurfaceAppId, UpdateExternalSurfaceTitle, WorkspaceStack,
    WorkspaceStackId, WorkspaceTab, WorkspaceTabId,
};
use vmux_test::TestCorePlugins;

use super::invariants::{assert_all_core_invariants, collect_subtree};
use super::overlays_and_panels::random_overlay_placement;
use super::{SplitMix64, TraceCtx};

struct CoreModel {
    app: App,
    roots: Vec<Entity>,
    overlays: Vec<Entity>,
    panels: Vec<Entity>,
    next_id: u64,
    dead_entities: Vec<Entity>,
}

impl CoreModel {
    fn new(rng: &mut SplitMix64) -> Self {
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, LayoutPlugin { runtime: false }));
        let mut model = Self {
            app,
            roots: Vec::new(),
            overlays: Vec::new(),
            panels: Vec::new(),
            next_id: 1,
            dead_entities: Vec::new(),
        };
        for _ in 0..2 {
            model.spawn_workspace(rng);
        }
        model.app.update();
        model
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn spawn_workspace(&mut self, rng: &mut SplitMix64) -> Entity {
        let ws_id = self.alloc_id();
        let root = self
            .app
            .world_mut()
            .spawn((
                Name::new(format!("workspace-{ws_id}")),
                OverlayViewport {
                    width: rng.next_f32(800.0, 1600.0),
                    height: rng.next_f32(500.0, 1000.0),
                },
            ))
            .id();
        self.roots.push(root);

        for idx in 0..2 {
            let tab_id = self.alloc_id();
            let mut tab_cmd = self.app.world_mut().spawn((
                Name::new(format!("tab-{tab_id}")),
                WorkspaceTab,
                WorkspaceTabId(format!("tab-{tab_id}")),
                ChildOf(root),
            ));
            if idx == 0 {
                tab_cmd.insert(Active);
            }
            let tab = tab_cmd.id();
            let pane_id = self.alloc_id();
            let pane = self
                .app
                .world_mut()
                .spawn((
                    Pane,
                    PaneId(format!("pane-{pane_id}")),
                    PaneSize::default(),
                    ChildOf(tab),
                ))
                .id();
            let stack_id = self.alloc_id();
            self.app.world_mut().spawn((
                WorkspaceStack,
                WorkspaceStackId(format!("stack-{stack_id}")),
                Active,
                ChildOf(pane),
            ));
        }

        for edge in [
            SidePanelEdge::Left,
            SidePanelEdge::Right,
            SidePanelEdge::Bottom,
        ] {
            let min = rng.next_f32(120.0, 200.0);
            let max = rng.next_f32(360.0, 640.0);
            let panel = self
                .app
                .world_mut()
                .spawn((
                    SidePanel,
                    edge,
                    SidePanelMode::Docked,
                    SidePanelOpen(rng.next_bool()),
                    SidePanelSize {
                        current: rng.next_f32(min, max),
                        min,
                        max,
                    },
                    ChildOf(root),
                ))
                .id();
            self.panels.push(panel);
        }

        for _ in 0..2 {
            let oid = self.alloc_id();
            let overlay = self
                .app
                .world_mut()
                .spawn((
                    Overlay,
                    OverlayId(format!("overlay-{oid}")),
                    OverlayOpen(false),
                    OverlayPlacement::default(),
                    OverlaySize {
                        width: rng.next_f32(180.0, 420.0),
                        height: rng.next_f32(120.0, 300.0),
                    },
                    OverlayBehavior {
                        blocking: rng.next_bool(),
                        dismiss_on_outside: rng.next_bool(),
                        dismiss_on_escape: rng.next_bool(),
                        restore_focus: rng.next_bool(),
                    },
                    ChildOf(root),
                ))
                .id();
            self.overlays.push(overlay);
        }
        root
    }

    fn live_tabs(&mut self) -> Vec<(Entity, Entity)> {
        let mut q = self
            .app
            .world_mut()
            .query_filtered::<(Entity, &ChildOf), With<WorkspaceTab>>();
        q.iter(self.app.world())
            .map(|(tab, parent)| (tab, parent.parent()))
            .collect()
    }

    fn live_leaves(&mut self) -> Vec<Entity> {
        let mut q = self
            .app
            .world_mut()
            .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>();
        q.iter(self.app.world()).collect()
    }

    fn live_splits(&mut self) -> Vec<Entity> {
        let mut q = self
            .app
            .world_mut()
            .query_filtered::<Entity, With<PaneSplit>>();
        q.iter(self.app.world()).collect()
    }

    fn live_stacks(&mut self) -> Vec<(Entity, Entity)> {
        let mut q = self
            .app
            .world_mut()
            .query_filtered::<(Entity, &ChildOf), With<WorkspaceStack>>();
        q.iter(self.app.world())
            .map(|(stack, parent)| (stack, parent.parent()))
            .collect()
    }

    fn live_surfaces(&mut self) -> Vec<(ExternalSurfaceId, Entity)> {
        let mut q = self
            .app
            .world_mut()
            .query::<(&ExternalSurfaceId, &ExternalSurfacePane)>();
        q.iter(self.app.world())
            .map(|(id, pane)| (*id, pane.0))
            .collect()
    }

    fn live_overlays(&mut self) -> Vec<Entity> {
        self.overlays
            .retain(|&e| self.app.world().get_entity(e).is_ok());
        self.overlays.clone()
    }

    fn live_panels(&mut self) -> Vec<Entity> {
        self.panels
            .retain(|&e| self.app.world().get_entity(e).is_ok());
        self.panels.clone()
    }

    fn split_native_leaf(&mut self, leaf: Entity, dir: PaneSplitDirection) {
        let Some(parent) = self.app.world().get::<ChildOf>(leaf).map(ChildOf::parent) else {
            return;
        };
        let split = self
            .app
            .world_mut()
            .spawn((
                Pane,
                PaneSplit { direction: dir },
                PaneSize::default(),
                ChildOf(parent),
            ))
            .id();
        self.app.world_mut().entity_mut(leaf).insert(ChildOf(split));
        let new_id = self.alloc_id();
        let sibling = self
            .app
            .world_mut()
            .spawn((
                Pane,
                PaneId(format!("pane-{new_id}")),
                PaneSize::default(),
                ChildOf(split),
            ))
            .id();
        let stack_id = self.alloc_id();
        self.app.world_mut().spawn((
            WorkspaceStack,
            WorkspaceStackId(format!("stack-{stack_id}")),
            Active,
            ChildOf(sibling),
        ));
    }

    fn collapse_and_close_leaf(&mut self, leaf: Entity) -> bool {
        let is_surface = {
            let mut q = self.app.world_mut().query::<&ExternalSurfacePane>();
            q.iter(self.app.world()).any(|link| link.0 == leaf)
        };
        if is_surface {
            return false;
        }
        let Some(parent) = self.app.world().get::<ChildOf>(leaf).map(ChildOf::parent) else {
            return false;
        };
        if self.app.world().get::<PaneSplit>(parent).is_none() {
            return false;
        }
        let siblings: Vec<Entity> = self
            .app
            .world()
            .get::<Children>(parent)
            .map(|kids| {
                kids.iter()
                    .filter(|&c| c != leaf && self.app.world().get::<Pane>(c).is_some())
                    .collect()
            })
            .unwrap_or_default();
        self.app.world_mut().despawn(leaf);
        self.dead_entities.push(leaf);
        if siblings.len() == 1 {
            let survivor = siblings[0];
            if let Some(grandparent) = self.app.world().get::<ChildOf>(parent).map(ChildOf::parent)
            {
                self.app
                    .world_mut()
                    .entity_mut(survivor)
                    .insert(ChildOf(grandparent));
                self.app.world_mut().despawn(parent);
                self.dead_entities.push(parent);
            }
        }
        true
    }

    fn run_step(&mut self, rng: &mut SplitMix64, step: usize, ctx: &mut TraceCtx) {
        match rng.next_usize(15) {
            0 => {
                let leaves = self.live_leaves();
                if !leaves.is_empty() && leaves.len() < 16 {
                    let leaf = leaves[rng.next_usize(leaves.len())];
                    let dir = if rng.next_bool() {
                        PaneSplitDirection::Row
                    } else {
                        PaneSplitDirection::Column
                    };
                    self.split_native_leaf(leaf, dir);
                    ctx.record(step, format!("split_native_leaf({leaf:?}, {dir:?})"));
                }
            }
            1 => {
                let leaves = self.live_leaves();
                if !leaves.is_empty() {
                    let leaf = leaves[rng.next_usize(leaves.len())];
                    let closed = self.collapse_and_close_leaf(leaf);
                    ctx.record(step, format!("close_native_leaf({leaf:?}) -> {closed}"));
                }
            }
            2 => {
                let tabs = self.live_tabs();
                let leaves = self.live_leaves();
                if !tabs.is_empty() && !leaves.is_empty() {
                    let (tab, _) = tabs[rng.next_usize(tabs.len())];
                    let target = if rng.next_usize(5) == 0 && !self.dead_entities.is_empty() {
                        self.dead_entities[rng.next_usize(self.dead_entities.len())]
                    } else {
                        leaves[rng.next_usize(leaves.len())]
                    };
                    self.app.world_mut().write_message(SelectRequest {
                        root: tab,
                        pane: target,
                    });
                    ctx.record(step, format!("select_pane(root={tab:?}, pane={target:?})"));
                }
            }
            3 => {
                let splits = self.live_splits();
                if !splits.is_empty() {
                    let split = splits[rng.next_usize(splits.len())];
                    let mut kids: Vec<Entity> = self
                        .app
                        .world()
                        .get::<Children>(split)
                        .map(|c| c.iter().collect())
                        .unwrap_or_default();
                    if kids.len() >= 2 {
                        kids.reverse();
                        for &kid in &kids {
                            self.app.world_mut().entity_mut(kid).remove::<ChildOf>();
                        }
                        for &kid in &kids {
                            self.app.world_mut().entity_mut(kid).insert(ChildOf(split));
                        }
                        ctx.record(step, format!("reorder_split_children({split:?})"));
                    }
                }
            }
            4 => {
                let tabs = self.live_tabs();
                if !tabs.is_empty() {
                    let (tab, root) = tabs[rng.next_usize(tabs.len())];
                    let choose_root = if rng.next_usize(6) == 0 && self.roots.len() > 1 {
                        self.roots[rng.next_usize(self.roots.len())]
                    } else {
                        root
                    };
                    self.app.world_mut().write_message(SelectWorkspaceTab {
                        root: choose_root,
                        tab,
                    });
                    ctx.record(
                        step,
                        format!("select_workspace_tab(root={choose_root:?}, tab={tab:?})"),
                    );
                }
            }
            5 => {
                if !self.roots.is_empty() && self.live_tabs().len() < 8 {
                    let root = self.roots[rng.next_usize(self.roots.len())];
                    let tab_id = self.alloc_id();
                    let tab = self
                        .app
                        .world_mut()
                        .spawn((
                            Name::new(format!("tab-{tab_id}")),
                            WorkspaceTab,
                            WorkspaceTabId(format!("tab-{tab_id}")),
                            ChildOf(root),
                        ))
                        .id();
                    let pane_id = self.alloc_id();
                    let pane = self
                        .app
                        .world_mut()
                        .spawn((
                            Pane,
                            PaneId(format!("pane-{pane_id}")),
                            PaneSize::default(),
                            ChildOf(tab),
                        ))
                        .id();
                    let stack_id = self.alloc_id();
                    self.app.world_mut().spawn((
                        WorkspaceStack,
                        WorkspaceStackId(format!("stack-{stack_id}")),
                        Active,
                        ChildOf(pane),
                    ));
                    ctx.record(
                        step,
                        format!("add_workspace_tab(root={root:?}, tab={tab:?})"),
                    );
                }
            }
            6 => {
                let leaves = self.live_leaves();
                let stacks = self.live_stacks();
                if rng.next_bool() && !leaves.is_empty() && stacks.len() < 24 {
                    let pane = leaves[rng.next_usize(leaves.len())];
                    let stack_id = self.alloc_id();
                    let stack = self
                        .app
                        .world_mut()
                        .spawn((
                            WorkspaceStack,
                            WorkspaceStackId(format!("stack-{stack_id}")),
                            ChildOf(pane),
                        ))
                        .id();
                    self.app
                        .world_mut()
                        .write_message(SelectWorkspaceStack { pane, stack });
                    ctx.record(
                        step,
                        format!("add_select_stack(pane={pane:?}, stack={stack:?})"),
                    );
                } else if !stacks.is_empty() {
                    let (stack, pane) = stacks[rng.next_usize(stacks.len())];
                    if rng.next_bool() {
                        self.app
                            .world_mut()
                            .write_message(SelectWorkspaceStack { pane, stack });
                        ctx.record(
                            step,
                            format!("select_stack(pane={pane:?}, stack={stack:?})"),
                        );
                    } else {
                        self.app.world_mut().despawn(stack);
                        self.dead_entities.push(stack);
                        ctx.record(step, format!("despawn_stack({stack:?})"));
                    }
                }
            }
            7 => {
                let leaves = self.live_leaves();
                if !leaves.is_empty() {
                    let pane = leaves[rng.next_usize(leaves.len())];
                    self.app.world_mut().write_message(TogglePaneZoom { pane });
                    ctx.record(step, format!("toggle_pane_zoom({pane:?})"));
                }
            }
            8 => {
                let tabs = self.live_tabs();
                let leaves = self.live_leaves();
                let surfaces = self.live_surfaces();
                if !tabs.is_empty() && surfaces.len() < 8 {
                    let parent = if rng.next_bool() && !leaves.is_empty() {
                        leaves[rng.next_usize(leaves.len())]
                    } else {
                        tabs[rng.next_usize(tabs.len())].0
                    };
                    let sid = ExternalSurfaceId(self.alloc_id());
                    let dir = match rng.next_usize(3) {
                        0 => Some(PaneSplitDirection::Row),
                        1 => Some(PaneSplitDirection::Column),
                        _ => None,
                    };
                    let kind = if rng.next_bool() {
                        ExternalSurfaceKind::XdgToplevel
                    } else {
                        ExternalSurfaceKind::XWayland
                    };
                    self.app.world_mut().write_message(MapExternalSurface {
                        surface_id: sid,
                        kind,
                        title: format!("App-{}", sid.0),
                        app_id: ExternalAppId(format!("app.{}", sid.0)),
                        parent,
                        split_direction: dir,
                        initial_bounds: ExternalSurfaceBounds {
                            x: 0,
                            y: 0,
                            width: 640,
                            height: 480,
                            scale_factor: 1.0,
                        },
                        activate: rng.next_bool(),
                    });
                    ctx.record(
                        step,
                        format!(
                            "map_external_surface(id={}, parent={parent:?}, dir={dir:?})",
                            sid.0
                        ),
                    );
                }
            }
            9 => {
                let surfaces = self.live_surfaces();
                if !surfaces.is_empty() {
                    let (sid, pane) = surfaces[rng.next_usize(surfaces.len())];
                    match rng.next_usize(6) {
                        0 => {
                            self.app
                                .world_mut()
                                .write_message(ActivateExternalSurface { surface_id: sid });
                            ctx.record(step, format!("activate_surface({})", sid.0));
                        }
                        1 => {
                            let fs = rng.next_bool();
                            self.app
                                .world_mut()
                                .write_message(FullscreenSurfaceRequest {
                                    surface_id: sid,
                                    fullscreen: fs,
                                });
                            ctx.record(step, format!("fullscreen_surface({}, {fs})", sid.0));
                        }
                        2 => {
                            self.app
                                .world_mut()
                                .write_message(CloseExternalSurfacePane { pane });
                            ctx.record(step, format!("close_surface_pane({pane:?})"));
                        }
                        3 => {
                            self.app
                                .world_mut()
                                .write_message(UnmapExternalSurface { surface_id: sid });
                            if surfaces.len() >= 2 && rng.next_usize(4) == 0 {
                                let (other_sid, _) = surfaces[rng.next_usize(surfaces.len())];
                                if other_sid != sid {
                                    self.app.world_mut().write_message(UnmapExternalSurface {
                                        surface_id: other_sid,
                                    });
                                    ctx.record(
                                        step,
                                        format!("unmap_surfaces({}, {})", sid.0, other_sid.0),
                                    );
                                } else {
                                    ctx.record(step, format!("unmap_surface({})", sid.0));
                                }
                            } else {
                                ctx.record(step, format!("unmap_surface({})", sid.0));
                            }
                        }
                        4 => {
                            self.app
                                .world_mut()
                                .write_message(UpdateExternalSurfaceTitle {
                                    surface_id: sid,
                                    title: format!("Title-{step}"),
                                });
                            ctx.record(step, format!("update_surface_title({})", sid.0));
                        }
                        _ => {
                            self.app
                                .world_mut()
                                .write_message(UpdateExternalSurfaceAppId {
                                    surface_id: sid,
                                    app_id: ExternalAppId(format!("id.{step}")),
                                });
                            ctx.record(step, format!("update_surface_app_id({})", sid.0));
                        }
                    }
                }
            }
            10 => {
                let overlays = self.live_overlays();
                if !overlays.is_empty() {
                    let overlay = overlays[rng.next_usize(overlays.len())];
                    let leaves = self.live_leaves();
                    let prev = if rng.next_bool() && !leaves.is_empty() {
                        Some(leaves[rng.next_usize(leaves.len())])
                    } else {
                        None
                    };
                    self.app.world_mut().write_message(OpenOverlay {
                        overlay,
                        previous_focus: prev,
                    });
                    ctx.record(step, format!("open_overlay({overlay:?}, prev={prev:?})"));
                }
            }
            11 => {
                let overlays = self.live_overlays();
                match rng.next_usize(4) {
                    0 if !overlays.is_empty() => {
                        let overlay = overlays[rng.next_usize(overlays.len())];
                        self.app.world_mut().write_message(CloseOverlay { overlay });
                        ctx.record(step, format!("close_overlay({overlay:?})"));
                    }
                    1 => {
                        self.app.world_mut().write_message(DismissTopOverlay);
                        ctx.record(step, "dismiss_top_overlay".into());
                    }
                    2 => {
                        let point =
                            Vec2::new(rng.next_f32(-50.0, 1700.0), rng.next_f32(-50.0, 1100.0));
                        self.app
                            .world_mut()
                            .write_message(DismissOutsideOverlay { point });
                        ctx.record(step, format!("dismiss_outside_overlay({point:?})"));
                    }
                    _ if !overlays.is_empty() => {
                        let overlay = overlays[rng.next_usize(overlays.len())];
                        let width = rng.next_f32(-20.0, 2000.0);
                        let height = rng.next_f32(-20.0, 1400.0);
                        self.app.world_mut().write_message(ResizeOverlay {
                            overlay,
                            width,
                            height,
                        });
                        let placement = random_overlay_placement(rng, &self.dead_entities);
                        self.app
                            .world_mut()
                            .write_message(MoveOverlay { overlay, placement });
                        ctx.record(
                            step,
                            format!("move_resize_overlay({overlay:?}, {width:.1}x{height:.1})"),
                        );
                    }
                    _ => {}
                }
            }
            12 | 13 => {
                let panels = self.live_panels();
                if !panels.is_empty() {
                    let panel = panels[rng.next_usize(panels.len())];
                    match rng.next_usize(4) {
                        0 => {
                            self.app
                                .world_mut()
                                .write_message(ToggleSidePanel { panel });
                            ctx.record(step, format!("toggle_side_panel({panel:?})"));
                        }
                        1 => {
                            let open = rng.next_bool();
                            self.app
                                .world_mut()
                                .write_message(SetSidePanelOpen { panel, open });
                            ctx.record(step, format!("set_side_panel_open({panel:?}, {open})"));
                        }
                        2 => {
                            let size = rng.next_f32(-100.0, 1200.0);
                            self.app
                                .world_mut()
                                .write_message(ResizeSidePanel { panel, size });
                            ctx.record(step, format!("resize_side_panel({panel:?}, {size:.1})"));
                        }
                        _ => {
                            let mode = if rng.next_bool() {
                                SidePanelMode::Docked
                            } else {
                                SidePanelMode::Overlay
                            };
                            self.app
                                .world_mut()
                                .write_message(SetSidePanelMode { panel, mode });
                            ctx.record(step, format!("set_side_panel_mode({panel:?}, {mode:?})"));
                        }
                    }
                }
            }
            _ => {
                if self.roots.len() >= 2 {
                    let idx = rng.next_usize(self.roots.len());
                    let root = self.roots.remove(idx);
                    let descendants = collect_subtree(self.app.world(), root);
                    self.app.world_mut().despawn(root);
                    self.app.update();
                    for entity in &descendants {
                        ctx.check(
                            self.app.world().get_entity(*entity).is_err(),
                            format!("zombie entity {entity:?} survived despawn of {root:?}"),
                        );
                    }
                    self.dead_entities.extend(descendants);
                    let closing_ids: Vec<ExternalSurfaceId> = {
                        let mut q = self
                            .app
                            .world_mut()
                            .query::<(&ExternalSurfaceId, &ExternalSurfaceState)>();
                        q.iter(self.app.world())
                            .filter_map(|(id, state)| {
                                (*state == ExternalSurfaceState::Closing).then_some(*id)
                            })
                            .collect()
                    };
                    for surface_id in closing_ids {
                        self.app
                            .world_mut()
                            .write_message(UnmapExternalSurface { surface_id });
                    }
                    self.spawn_workspace(rng);
                    ctx.record(step, format!("despawn_respawn_workspace({root:?})"));
                }
            }
        }
        self.app.update();
        assert_all_core_invariants(self.app.world_mut(), &self.roots, ctx);
    }
}

#[test]
fn core_layout_state_machine_invariants_across_randomized_traces() {
    for seed in 1_u64..=450 {
        let mut rng = SplitMix64::new(seed);
        let mut model = CoreModel::new(&mut rng);
        let mut ctx = TraceCtx::new(seed);
        for step in 0..40 {
            model.run_step(&mut rng, step, &mut ctx);
        }
    }
}

#[test]
fn workspace_despawn_cascade_leaves_zero_zombie_entities_across_randomized_traces() {
    for seed in 30_001_u64..=30_250 {
        let mut rng = SplitMix64::new(seed);
        let mut model = CoreModel::new(&mut rng);
        let mut ctx = TraceCtx::new(seed);
        for step in 0..20 {
            model.run_step(&mut rng, step, &mut ctx);
        }
        let roots = model.roots.clone();
        for (idx, root) in roots.into_iter().enumerate() {
            let descendants = collect_subtree(model.app.world(), root);
            model.app.world_mut().despawn(root);
            model.app.update();
            ctx.record(20 + idx, format!("despawn_workspace({root:?})"));
            for entity in descendants {
                ctx.check(
                    model.app.world().get_entity(entity).is_err(),
                    format!("zombie child {entity:?} left behind after despawning {root:?}"),
                );
            }
        }
        let closing_ids: Vec<ExternalSurfaceId> = {
            let mut q = model
                .app
                .world_mut()
                .query::<(&ExternalSurfaceId, &ExternalSurfaceState)>();
            q.iter(model.app.world())
                .map(|(id, state)| {
                    ctx.check(
                        *state == ExternalSurfaceState::Closing,
                        format!("surface {id:?} stayed {state:?} after workspace despawn"),
                    );
                    *id
                })
                .collect()
        };
        for surface_id in closing_ids {
            model
                .app
                .world_mut()
                .write_message(UnmapExternalSurface { surface_id });
        }
        model.app.update();
        ctx.check(
            model
                .app
                .world_mut()
                .query::<&Pane>()
                .iter(model.app.world())
                .count()
                == 0,
            "zombie Pane survived full teardown",
        );
        ctx.check(
            model
                .app
                .world_mut()
                .query::<&WorkspaceTab>()
                .iter(model.app.world())
                .count()
                == 0,
            "zombie WorkspaceTab survived full teardown",
        );
        ctx.check(
            model
                .app
                .world_mut()
                .query::<&WorkspaceStack>()
                .iter(model.app.world())
                .count()
                == 0,
            "zombie WorkspaceStack survived full teardown",
        );
        ctx.check(
            model
                .app
                .world_mut()
                .query::<&Overlay>()
                .iter(model.app.world())
                .count()
                == 0,
            "zombie Overlay survived full teardown",
        );
        ctx.check(
            model
                .app
                .world_mut()
                .query::<&SidePanel>()
                .iter(model.app.world())
                .count()
                == 0,
            "zombie SidePanel survived full teardown",
        );
        ctx.check(
            model
                .app
                .world_mut()
                .query::<&ExternalSurfaceId>()
                .iter(model.app.world())
                .count()
                == 0,
            "zombie ExternalSurface survived full teardown",
        );
    }
}
