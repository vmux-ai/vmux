use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemState;
use vmux_ecs::Active;
use vmux_layout::{
    CloseExternalSurface, ConfigureExternalSurface, ExternalSurfaceId, ExternalSurfacePane,
    ExternalSurfaceState, Hierarchy, Overlay, OverlayBehavior, OverlayBounds, OverlayClosed,
    OverlayOpen, OverlayPreviousFocus, OverlayViewport, Pane, PaneSplit, PaneSplitDirection,
    SelectionChanged, SidePanel, SidePanelChanged, SidePanelSize, WorkspaceStack,
    WorkspaceStackSelected, WorkspaceTab, WorkspaceTabSelected, WorkspaceZoomed,
};

use super::TraceCtx;

pub fn collect_subtree(world: &World, root: Entity) -> Vec<Entity> {
    let mut visited = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        if !seen.insert(entity) || world.get_entity(entity).is_err() {
            continue;
        }
        visited.push(entity);
        if let Some(children) = world.get::<Children>(entity) {
            for child in children.iter() {
                stack.push(child);
            }
        }
    }
    visited
}

pub fn assert_tree_symmetry_and_acyclicity(world: &mut World, ctx: &TraceCtx) {
    let child_of_pairs: Vec<(Entity, Entity)> = {
        let mut query = world.query::<(Entity, &ChildOf)>();
        query
            .iter(world)
            .map(|(entity, parent)| (entity, parent.parent()))
            .collect()
    };
    let parent_map: HashMap<Entity, Entity> = child_of_pairs.iter().copied().collect();

    for &(entity, parent) in &child_of_pairs {
        ctx.check(
            world.get_entity(parent).is_ok(),
            format!("dangling ChildOf parent {parent:?} for {entity:?}"),
        );
        let has_backlink = world
            .get::<Children>(parent)
            .is_some_and(|children| children.contains(&entity));
        ctx.check(
            has_backlink,
            format!("asymmetric hierarchy: {entity:?} ChildOf({parent:?}) missing from Children"),
        );
        let mut cursor = entity;
        let mut seen = HashSet::new();
        while let Some(&next) = parent_map.get(&cursor) {
            ctx.check(
                seen.insert(cursor),
                format!("cycle detected in ChildOf graph at {cursor:?}"),
            );
            cursor = next;
        }
    }

    let children_lists: Vec<(Entity, Vec<Entity>)> = {
        let mut query = world.query::<(Entity, &Children)>();
        query
            .iter(world)
            .map(|(entity, children)| (entity, children.iter().collect()))
            .collect()
    };
    for (parent, children) in children_lists {
        let mut unique = HashSet::new();
        for child in children {
            ctx.check(
                unique.insert(child),
                format!("duplicate child {child:?} under parent {parent:?}"),
            );
            ctx.check(
                world.get_entity(child).is_ok(),
                format!("dangling child {child:?} in Children of {parent:?}"),
            );
            ctx.check(
                world.get::<ChildOf>(child).map(ChildOf::parent) == Some(parent),
                format!("asymmetric Children: {parent:?} lists {child:?} with different ChildOf"),
            );
        }
    }
}

pub fn assert_pane_topology_invariants(world: &mut World, roots: &[Entity], ctx: &TraceCtx) {
    let splits: Vec<Entity> = {
        let mut query = world.query_filtered::<Entity, With<PaneSplit>>();
        query.iter(world).collect()
    };
    for split in splits {
        ctx.check(
            world.get::<Pane>(split).is_some(),
            format!("PaneSplit {split:?} missing Pane marker"),
        );
        let pane_children = world
            .get::<Children>(split)
            .map(|children| {
                children
                    .iter()
                    .filter(|&child| world.get::<Pane>(child).is_some())
                    .count()
            })
            .unwrap_or(0);
        ctx.check(
            pane_children >= 2,
            format!("orphaned/degenerate PaneSplit {split:?} with {pane_children} pane child(ren)"),
        );
    }

    let panes: Vec<Entity> = {
        let mut query = world.query_filtered::<Entity, With<Pane>>();
        query.iter(world).collect()
    };
    let mut hierarchy_state = SystemState::<Hierarchy>::new(world);
    let hierarchy = hierarchy_state.get(world).unwrap();
    for &root in roots {
        if world.get_entity(root).is_err() {
            continue;
        }
        for &pane in &panes {
            if !hierarchy.contains(root, pane) {
                continue;
            }
            let first = hierarchy.first_leaf_in(root, pane);
            ctx.check(
                first.is_some_and(|leaf| hierarchy.is_leaf(leaf) && hierarchy.contains(root, leaf)),
                format!("first_leaf_in({root:?}, {pane:?}) returned invalid leaf {first:?}"),
            );
            if hierarchy.is_leaf(pane) {
                for axis in [PaneSplitDirection::Row, PaneSplitDirection::Column] {
                    for after in [false, true] {
                        if let Some(neighbor) = hierarchy.neighbor_in(root, pane, axis, after) {
                            ctx.check(
                                neighbor != pane
                                    && hierarchy.is_leaf(neighbor)
                                    && hierarchy.contains(root, neighbor),
                                format!("neighbor_in returned invalid {neighbor:?} for {pane:?}"),
                            );
                        }
                    }
                }
            }
        }
    }
}

pub fn assert_workspace_and_focus_invariants(world: &mut World, roots: &[Entity], ctx: &TraceCtx) {
    let active_tabs: Vec<(Entity, Option<Entity>)> = {
        let mut query = world
            .query_filtered::<(Entity, Option<&ChildOf>), (With<WorkspaceTab>, With<Active>)>();
        query
            .iter(world)
            .map(|(entity, parent)| (entity, parent.map(ChildOf::parent)))
            .collect()
    };
    let mut active_tab_per_root: HashMap<Entity, Entity> = HashMap::new();
    for (tab, parent) in active_tabs {
        if let Some(root) = parent {
            ctx.check(
                world.get_entity(root).is_ok(),
                format!("Active WorkspaceTab {tab:?} parent {root:?} missing"),
            );
            ctx.check(
                active_tab_per_root.insert(root, tab).is_none(),
                format!("multiple Active WorkspaceTabs under root {root:?}"),
            );
        }
    }

    let active_stacks: Vec<(Entity, Option<Entity>)> = {
        let mut query = world
            .query_filtered::<(Entity, Option<&ChildOf>), (With<WorkspaceStack>, With<Active>)>();
        query
            .iter(world)
            .map(|(entity, parent)| (entity, parent.map(ChildOf::parent)))
            .collect()
    };
    let mut active_stack_per_pane: HashMap<Entity, Entity> = HashMap::new();
    for (stack, parent) in active_stacks {
        ctx.check(
            parent.is_some(),
            format!("Active WorkspaceStack {stack:?} has no parent pane"),
        );
        let pane = parent.unwrap();
        ctx.check(
            world.get::<Pane>(pane).is_some(),
            format!("Active WorkspaceStack {stack:?} parent {pane:?} is not a live Pane"),
        );
        ctx.check(
            active_stack_per_pane.insert(pane, stack).is_none(),
            format!("multiple Active WorkspaceStacks under pane {pane:?}"),
        );
    }

    let selections: Vec<SelectionChanged> = world
        .resource_mut::<Messages<SelectionChanged>>()
        .drain()
        .collect();
    let mut hierarchy_state = SystemState::<Hierarchy>::new(world);
    let hierarchy = hierarchy_state.get(world).unwrap();
    for event in selections {
        ctx.check(
            hierarchy.is_leaf(event.pane) && hierarchy.contains(event.root, event.pane),
            format!(
                "SelectionChanged for non-leaf/foreign pane {:?} under {:?}",
                event.pane, event.root
            ),
        );
    }

    let active_surface_panes: Vec<Entity> = {
        let mut query = world.query::<&ExternalSurfacePane>();
        query
            .iter(world)
            .map(|link| link.0)
            .filter(|&pane| world.get::<Active>(pane).is_some())
            .collect()
    };
    let mut hierarchy_state = SystemState::<Hierarchy>::new(world);
    let hierarchy = hierarchy_state.get(world).unwrap();
    for &root in roots {
        if world.get_entity(root).is_err() {
            continue;
        }
        let tabs: Vec<Entity> = world
            .get::<Children>(root)
            .map(|kids| {
                kids.iter()
                    .filter(|&e| world.get::<WorkspaceTab>(e).is_some())
                    .collect()
            })
            .unwrap_or_default();
        for tab in tabs {
            let count = active_surface_panes
                .iter()
                .filter(|&&pane| hierarchy.contains(tab, pane))
                .count();
            ctx.check(
                count <= 1,
                format!("tab {tab:?} has {count} Active external surface panes"),
            );
        }
    }
}

pub fn assert_overlay_side_panel_and_surface_invariants(world: &mut World, ctx: &TraceCtx) {
    let default_viewport = {
        let mut q = world.query::<&OverlayViewport>();
        q.iter(world).next().copied().unwrap_or_default()
    };
    let overlays: Vec<(
        Entity,
        bool,
        Option<OverlayBounds>,
        Option<OverlayPreviousFocus>,
    )> = {
        let mut q = world.query_filtered::<(
            Entity,
            &OverlayOpen,
            Option<&OverlayBounds>,
            Option<&OverlayPreviousFocus>,
        ), With<Overlay>>();
        q.iter(world)
            .map(|(e, open, bounds, prev)| (e, open.0, bounds.copied(), prev.copied()))
            .collect()
    };
    for (entity, is_open, bounds, prev_focus) in overlays {
        if !is_open {
            ctx.check(
                prev_focus.is_none(),
                format!("closed overlay {entity:?} leaked OverlayPreviousFocus {prev_focus:?}"),
            );
        }
        ctx.check(
            bounds.is_some(),
            format!("overlay {entity:?} missing computed OverlayBounds"),
        );
        let rect = bounds.unwrap();
        let mut viewport = default_viewport;
        let mut cursor = entity;
        while let Some(parent) = world.get::<ChildOf>(cursor) {
            let ancestor = parent.parent();
            if let Some(found) = world.get::<OverlayViewport>(ancestor) {
                viewport = *found;
                break;
            }
            cursor = ancestor;
        }
        ctx.check(
            rect.x.is_finite()
                && rect.y.is_finite()
                && rect.width.is_finite()
                && rect.height.is_finite()
                && rect.x >= -0.01
                && rect.y >= -0.01
                && rect.width >= 0.0
                && rect.height >= 0.0
                && rect.x + rect.width <= viewport.width + 0.05
                && rect.y + rect.height <= viewport.height + 0.05,
            format!("overlay {entity:?} bounds {rect:?} exceed viewport {viewport:?}"),
        );
    }

    let closed_overlays: Vec<OverlayClosed> = world
        .resource_mut::<Messages<OverlayClosed>>()
        .drain()
        .collect();
    for event in closed_overlays {
        if let Some(open) = world.get::<OverlayOpen>(event.overlay) {
            ctx.check(
                !open.0,
                format!(
                    "OverlayClosed emitted for still-open overlay {:?}",
                    event.overlay
                ),
            );
            ctx.check(
                world.get::<OverlayPreviousFocus>(event.overlay).is_none(),
                format!(
                    "OverlayClosed left OverlayPreviousFocus on {:?}",
                    event.overlay
                ),
            );
            let restore = world
                .get::<OverlayBehavior>(event.overlay)
                .copied()
                .unwrap_or_default()
                .restore_focus;
            if !restore {
                ctx.check(
                    event.restore_focus.is_none(),
                    "OverlayClosed restored focus despite restore_focus=false",
                );
            }
        }
    }

    let panels: Vec<(Entity, SidePanelSize)> = {
        let mut q = world.query_filtered::<(Entity, &SidePanelSize), With<SidePanel>>();
        q.iter(world).map(|(e, size)| (e, *size)).collect()
    };
    for (panel, size) in panels {
        let min = size.min.max(0.0);
        let max = size.max.max(min);
        ctx.check(
            size.current.is_finite() && size.current >= min - 0.01 && size.current <= max + 0.01,
            format!("SidePanel {panel:?} size {size:?} outside [{min}, {max}]"),
        );
    }
    let panel_changes: Vec<SidePanelChanged> = world
        .resource_mut::<Messages<SidePanelChanged>>()
        .drain()
        .collect();
    for change in panel_changes {
        ctx.check(
            world.get::<SidePanel>(change.panel).is_some() && change.size.is_finite(),
            format!("invalid SidePanelChanged {change:?}"),
        );
    }

    let surfaces: Vec<(Entity, ExternalSurfaceId, ExternalSurfaceState, Entity)> = {
        let mut q = world.query::<(
            Entity,
            &ExternalSurfaceId,
            &ExternalSurfaceState,
            &ExternalSurfacePane,
        )>();
        q.iter(world)
            .map(|(e, id, state, pane)| (e, *id, *state, pane.0))
            .collect()
    };
    let mut seen_ids = HashSet::new();
    for (entity, id, state, pane) in surfaces {
        ctx.check(
            seen_ids.insert(id),
            format!("duplicate ExternalSurfaceId {id:?} on {entity:?}"),
        );
        if state != ExternalSurfaceState::Closing {
            ctx.check(
                world.get::<Pane>(pane).is_some() && world.get::<PaneSplit>(pane).is_none(),
                format!("non-closing surface {id:?} points to non-leaf/dead pane {pane:?}"),
            );
            let zoomed = world
                .get::<WorkspaceZoomed>(pane)
                .is_some_and(|value| value.0);
            if state == ExternalSurfaceState::Mapped {
                ctx.check(
                    !zoomed,
                    format!("Mapped surface {id:?} has WorkspaceZoomed(true)"),
                );
            } else if state == ExternalSurfaceState::Maximized {
                ctx.check(
                    zoomed,
                    format!("Maximized surface {id:?} lacks WorkspaceZoomed(true)"),
                );
            }
        }
    }
    let _ = world
        .resource_mut::<Messages<WorkspaceTabSelected>>()
        .drain()
        .count();
    let _ = world
        .resource_mut::<Messages<WorkspaceStackSelected>>()
        .drain()
        .count();
    let _ = world
        .resource_mut::<Messages<ConfigureExternalSurface>>()
        .drain()
        .count();
    let _ = world
        .resource_mut::<Messages<CloseExternalSurface>>()
        .drain()
        .count();
}

pub fn assert_all_core_invariants(world: &mut World, roots: &[Entity], ctx: &TraceCtx) {
    assert_tree_symmetry_and_acyclicity(world, ctx);
    assert_pane_topology_invariants(world, roots, ctx);
    assert_workspace_and_focus_invariants(world, roots, ctx);
    assert_overlay_side_panel_and_surface_invariants(world, ctx);
}
