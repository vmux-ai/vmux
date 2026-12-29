use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use taffy::style_helpers;

use crate::TaffyStyle;
use crate::computed::{ComputedNode, Insets};
use crate::node::Node;
use crate::tree::{FlexNode, LayoutContext, Tree};
use crate::{LayoutSystems, PrimaryViewport, Viewport};

pub struct FlexPlugin;

impl Plugin for FlexPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (
                LayoutSystems::Viewport,
                LayoutSystems::Layout,
                LayoutSystems::PostLayout,
            )
                .chain(),
        )
        .configure_sets(
            PostUpdate,
            (LayoutPhase::Sync, LayoutPhase::Compute)
                .chain()
                .in_set(LayoutSystems::Layout),
        )
        .add_systems(
            PostUpdate,
            (
                (prune_tree, resolve_roots, sync_tree)
                    .chain()
                    .in_set(LayoutPhase::Sync),
                (compute_layouts, publish_computed)
                    .chain()
                    .in_set(LayoutPhase::Compute),
            ),
        );
        if app
            .world_mut()
            .query_filtered::<Entity, With<Tree>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Flex tree"), Tree::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LayoutPhase {
    Sync,
    Compute,
}

fn prune_tree(
    mut tree: Single<&mut Tree>,
    mut removed_children: RemovedComponents<Children>,
    mut removed_nodes: RemovedComponents<Node>,
    nodes: Query<(), With<Node>>,
) {
    let tree: &mut Tree = &mut tree;
    for entity in removed_children.read() {
        if let Some(parent) = tree.entities.get(&entity).copied() {
            let _ = tree.taffy.0.set_children(parent.id, &[]);
        }
    }
    for entity in removed_nodes.read() {
        if nodes.contains(entity) {
            continue;
        }
        tree.contexts.remove(&entity);
        if let Some(node) = tree.entities.remove(&entity) {
            if let Some(viewport) = node.viewport {
                let _ = tree.taffy.0.remove(viewport);
            }
            let _ = tree.taffy.0.remove(node.id);
        }
    }
}

fn resolve_roots(
    mut tree: Single<&mut Tree>,
    contexts: Query<&LayoutContext>,
    primary: Query<Entity, (With<PrimaryViewport>, With<LayoutContext>)>,
    roots: Query<(Entity, Option<Ref<Viewport>>, Option<Ref<ChildOf>>), With<Node>>,
    nodes: Query<(), With<Node>>,
) {
    let tree: &mut Tree = &mut tree;
    tree.active_roots.clear();
    let primary_context = primary
        .single()
        .ok()
        .and_then(|entity| contexts.get(entity).ok().copied());
    for (root, viewport, parent) in &roots {
        let viewport = viewport.as_deref().copied();
        if let Some(parent_entity) = parent.map(|p| p.parent()) {
            if nodes.contains(parent_entity) {
                tree.contexts.remove(&root);
                if let Some(node) = tree.entities.get_mut(&root)
                    && let Some(vp) = node.viewport.take()
                {
                    let _ = tree.taffy.0.remove(vp);
                }
                continue;
            }
            if viewport.is_none() && !contexts.contains(root) {
                tree.contexts.remove(&root);
                continue;
            }
        }
        let context = match viewport {
            Some(v) => contexts.get(v.0).ok().copied(),
            None => contexts.get(root).ok().copied().or(primary_context),
        }
        .filter(|ctx| {
            let s = ctx.physical_size;
            ctx.scale_factor.is_finite()
                && ctx.scale_factor > 0.0
                && s.is_finite()
                && s.x > 0.0
                && s.y > 0.0
        });
        let Some(context) = context else {
            tree.contexts.remove(&root);
            continue;
        };
        let changed = tree.contexts.get(&root).copied() != Some(context);
        tree.contexts.insert(root, context);
        tree.active_roots.push((root, context, changed));
    }
}

fn sync_tree(
    mut tree: Single<&mut Tree>,
    nodes: Query<(Ref<Node>, Option<Ref<ChildOf>>)>,
    children: Query<Ref<Children>>,
) {
    let tree: &mut Tree = &mut tree;
    let active = tree.active_roots.clone();
    let mut stack = Vec::new();
    for (root, context, root_ctx_changed) in active {
        stack.push((root, root_ctx_changed, false));
        while let Some((entity, ctx_changed, expanded)) = stack.pop() {
            let Ok((node, parent)) = nodes.get(entity) else {
                continue;
            };
            if !expanded {
                let ctx_changed =
                    ctx_changed || node.is_added() || parent.is_some_and(|p| p.is_changed());
                if ctx_changed || node.is_changed() {
                    let style = TaffyStyle::from((&context, &*node)).0;
                    match tree.entities.get(&entity) {
                        Some(existing) => {
                            let _ = tree.taffy.0.set_style(existing.id, style);
                        }
                        None => {
                            if let Ok(id) = tree.taffy.0.new_leaf(style) {
                                tree.entities
                                    .insert(entity, FlexNode { id, viewport: None });
                            }
                        }
                    }
                }
                if let Ok(kids) = children.get(entity) {
                    stack.push((entity, ctx_changed, true));
                    for child in kids.iter().rev() {
                        stack.push((child, ctx_changed, false));
                    }
                }
            } else if let Some(parent_node) = tree.entities.get(&entity).copied()
                && let Ok(kids) = children.get(entity)
            {
                let gained = kids
                    .iter()
                    .any(|child| nodes.get(child).is_ok_and(|(n, _)| n.is_added()));
                if ctx_changed || node.is_added() || kids.is_changed() || gained {
                    let owned: Vec<Entity> = kids.iter().collect();
                    let mut ids = Vec::with_capacity(owned.len());
                    for &child in &owned {
                        if let Some(child_node) = tree.entities.get(&child) {
                            ids.push(child_node.id);
                        }
                    }
                    let _ = tree.taffy.0.set_children(parent_node.id, &ids);
                    for child in owned {
                        if let Some(child_node) = tree.entities.get_mut(&child)
                            && let Some(vp) = child_node.viewport.take()
                        {
                            tree.contexts.remove(&child);
                            let _ = tree.taffy.0.remove(vp);
                        }
                    }
                }
            }
        }
    }
}

fn compute_layouts(mut tree: Single<&mut Tree>) {
    let tree: &mut Tree = &mut tree;
    let active = tree.active_roots.clone();
    for (entity, context, _) in active {
        let Some(node) = tree.entities.get(&entity).copied() else {
            continue;
        };
        let viewport = match node.viewport {
            Some(viewport) => viewport,
            None => {
                let style = taffy::Style {
                    display: taffy::Display::Grid,
                    size: taffy::Size {
                        width: style_helpers::percent(1.0_f32),
                        height: style_helpers::percent(1.0_f32),
                    },
                    align_items: Some(taffy::AlignItems::START),
                    justify_items: Some(taffy::AlignItems::START),
                    ..Default::default()
                };
                let Ok(viewport) = tree.taffy.0.new_leaf(style) else {
                    continue;
                };
                if tree.taffy.0.add_child(viewport, node.id).is_err() {
                    let _ = tree.taffy.0.remove(viewport);
                    continue;
                }
                tree.entities.entry(entity).and_modify(|slot| {
                    slot.viewport = Some(viewport);
                });
                viewport
            }
        };
        let available = taffy::Size {
            width: taffy::AvailableSpace::Definite(context.physical_size.x),
            height: taffy::AvailableSpace::Definite(context.physical_size.y),
        };
        let _ = tree.taffy.0.compute_layout(viewport, available);
    }
}

fn publish_computed(
    tree: Single<&Tree>,
    children: Query<&Children>,
    mut out: Query<(Entity, &mut ComputedNode)>,
) {
    let mut pending = EntityHashMap::default();
    let mut stack = Vec::new();
    for &(root, context, _) in &tree.active_roots {
        stack.push((root, context.scale_factor.recip(), Vec2::ZERO, Vec2::ZERO));
    }
    while let Some((entity, inverse_scale_factor, parent_size, parent_center)) = stack.pop() {
        let Some(node) = tree.entities.get(&entity) else {
            continue;
        };
        let Ok(layout) = tree.taffy.0.layout(node.id) else {
            continue;
        };
        let size = Vec2::new(layout.size.width, layout.size.height);
        let location = Vec2::new(layout.location.x, layout.location.y);
        let padding = Insets {
            min: Vec2::new(layout.padding.left, layout.padding.top),
            max: Vec2::new(layout.padding.right, layout.padding.bottom),
        };
        let center = parent_center + location + 0.5 * (size - parent_size);
        pending.insert(
            entity,
            ComputedNode {
                size,
                center,
                padding,
                inverse_scale_factor,
            },
        );
        if let Ok(kids) = children.get(entity) {
            for child in kids.iter() {
                stack.push((child, inverse_scale_factor, size, center));
            }
        }
    }
    if pending.is_empty() {
        return;
    }
    if let Ok(chunks) = out.contiguous_iter_mut() {
        for (entities, computed) in chunks {
            let (values, mut ticks) = ContiguousMut::bypass_change_detection_split(computed);
            for (index, &entity) in entities.iter().enumerate() {
                let Some(&next) = pending.get(&entity) else {
                    continue;
                };
                let cur = &mut values[index];
                if (cur.size, cur.center, cur.inverse_scale_factor)
                    != (next.size, next.center, next.inverse_scale_factor)
                {
                    (cur.size, cur.center, cur.inverse_scale_factor) =
                        (next.size, next.center, next.inverse_scale_factor);
                    if let Ok(row) = u32::try_from(index) {
                        ticks.reborrow().slice(row..row + 1).mark_all_as_changed();
                    }
                }
                if cur.padding != next.padding {
                    cur.padding = next.padding;
                }
            }
        }
    } else {
        for (entity, mut cur) in &mut out {
            let Some(&next) = pending.get(&entity) else {
                continue;
            };
            if (cur.size, cur.center, cur.inverse_scale_factor)
                != (next.size, next.center, next.inverse_scale_factor)
            {
                (cur.size, cur.center, cur.inverse_scale_factor) =
                    (next.size, next.center, next.inverse_scale_factor);
            }
            if cur.padding != next.padding {
                cur.bypass_change_detection().padding = next.padding;
            }
        }
    }
}
