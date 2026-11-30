use std::collections::HashMap;

use bevy_ecs::prelude::{Entity, Query};
use dioxus_core::ElementId;
use vmux_flex::ComputedNode;

use crate::driver::dom::{TuiDom, TuiEffect};
use crate::driver::elements::NodeKind;
use crate::driver::grid::CellRect;

pub(super) fn apply_single_effect(
    page: Entity,
    dom: &mut TuiDom,
    effect: TuiEffect,
    entities: &HashMap<(Entity, ElementId), Entity>,
    computed: &Query<&ComputedNode>,
) {
    match effect {
        TuiEffect::Focus(id) => {
            if let Some(element) = dom.tree().find_by_string_id(&id) {
                dom.set_focused(Some(element));
            }
        }
        TuiEffect::ScrollTo { id, row } => {
            if let Some(element) = dom.tree().find_by_string_id(&id)
                && let Some(node) = dom.tree_mut().node_mut(element)
            {
                let x = node.scroll_override.map_or(0, |(x, _)| x);
                node.scroll_override = Some((x, row));
                dom.tree_mut().mark_dirty();
            }
        }
        TuiEffect::RevealFirst { ids, .. } => {
            let target = ids.iter().find_map(|id| dom.tree().find_by_string_id(id));
            if let Some(target) = target {
                reveal_element(page, dom, target, entities, computed);
            }
        }
        TuiEffect::PlaceCaret { id, byte } => {
            if let Some(element) = dom.tree().find_by_string_id(&id)
                && let Some(node) = dom.tree_mut().node_mut(element)
            {
                node.caret_override = Some(byte);
                dom.tree_mut().mark_dirty();
            }
        }
        TuiEffect::CaretToEnd(id) => {
            if let Some(element) = dom.tree().find_by_string_id(&id)
                && let Some(node) = dom.tree_mut().node_mut(element)
                && let NodeKind::TextInput { value, .. } = &node.spec.kind
            {
                node.caret_override = Some(value.len());
                dom.tree_mut().mark_dirty();
            }
        }
        TuiEffect::CopyClipboard(_) => {}
    }
}

fn reveal_element(
    page: Entity,
    dom: &mut TuiDom,
    target: ElementId,
    entities: &HashMap<(Entity, ElementId), Entity>,
    computed: &Query<&ComputedNode>,
) {
    let Some(target_entity) = entities.get(&(page, target)).copied() else {
        return;
    };
    let Ok(target_rect) = computed.get(target_entity).map(CellRect::from_computed) else {
        return;
    };
    let mut cursor = dom.tree().node(target).and_then(|node| node.parent);
    while let Some(ancestor) = cursor {
        let Some(node) = dom.tree().node(ancestor) else {
            break;
        };
        if matches!(node.spec.kind, NodeKind::ScrollView { .. }) {
            let Some(scroll_entity) = entities.get(&(page, ancestor)).copied() else {
                break;
            };
            if let Ok(scroll_rect) = computed.get(scroll_entity).map(CellRect::from_computed) {
                let rel_y = target_rect.y.saturating_sub(scroll_rect.y);
                let next_y = rel_y.saturating_sub(scroll_rect.height / 2);
                if let Some(scroll_node) = dom.tree_mut().node_mut(ancestor) {
                    let x = scroll_node.scroll_override.map_or(0, |(x, _)| x);
                    scroll_node.scroll_override = Some((x, next_y));
                    dom.tree_mut().mark_dirty();
                }
            }
            break;
        }
        cursor = node.parent;
    }
}
