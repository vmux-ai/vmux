use bevy_ecs::prelude::{Entity, Query, Res};
use bevy_ecs::system::SystemParam;
use dioxus_core::ElementId;
use vmux_flex::ComputedNode;

use crate::driver::dom::{TuiDom, TuiDomMut, TuiEffect};
use crate::elements::NodeKind;
use crate::grid::CellRect;

use super::TuiNodeIndex;

#[derive(SystemParam)]
pub(super) struct TuiEffectTargets<'w, 's> {
    index: Res<'w, TuiNodeIndex>,
    computed: Query<'w, 's, &'static ComputedNode>,
}

impl TuiEffectTargets<'_, '_> {
    pub(super) fn apply(&self, page: Entity, dom: &mut TuiDom, effect: TuiEffect) {
        match effect {
            TuiEffect::Focus(id) => {
                if let Some(element) = dom.tree().find_by_string_id(&id) {
                    TuiDomMut(dom).set_focused(Some(element));
                }
            }
            TuiEffect::ScrollTo { id, row } => {
                if let Some(element) = dom.tree().find_by_string_id(&id)
                    && let Some(node) = TuiDomMut(dom).tree_mut().node_mut(element)
                {
                    let x = node.scroll_override.map_or(0, |(x, _)| x);
                    node.scroll_override = Some((x, row));
                    TuiDomMut(dom).tree_mut().mark_dirty();
                }
            }
            TuiEffect::RevealFirst { ids, .. } => {
                let target = ids.iter().find_map(|id| dom.tree().find_by_string_id(id));
                if let Some(target) = target {
                    self.reveal(page, dom, target);
                }
            }
            TuiEffect::PlaceCaret { id, byte } => {
                if let Some(element) = dom.tree().find_by_string_id(&id)
                    && let Some(node) = TuiDomMut(dom).tree_mut().node_mut(element)
                {
                    node.caret_override = Some(byte);
                    TuiDomMut(dom).tree_mut().mark_dirty();
                }
            }
            TuiEffect::CaretToEnd(id) => {
                if let Some(element) = dom.tree().find_by_string_id(&id)
                    && let Some(node) = TuiDomMut(dom).tree_mut().node_mut(element)
                    && let NodeKind::TextInput { value, .. } = &node.spec.kind
                {
                    node.caret_override = Some(value.len());
                    TuiDomMut(dom).tree_mut().mark_dirty();
                }
            }
            TuiEffect::CopyClipboard(_) => {}
        }
    }

    fn reveal(&self, page: Entity, dom: &mut TuiDom, target: ElementId) {
        let Some(target_entity) = self.index.entities.get(&(page, target)).copied() else {
            return;
        };
        let Ok(target_rect) = self
            .computed
            .get(target_entity)
            .map(CellRect::from_computed)
        else {
            return;
        };
        let mut cursor = dom.tree().node(target).and_then(|node| node.parent);
        while let Some(ancestor) = cursor {
            let Some(node) = dom.tree().node(ancestor) else {
                break;
            };
            if matches!(node.spec.kind, NodeKind::ScrollView { .. }) {
                let Some(scroll_entity) = self.index.entities.get(&(page, ancestor)).copied()
                else {
                    break;
                };
                if let Ok(scroll_rect) = self
                    .computed
                    .get(scroll_entity)
                    .map(CellRect::from_computed)
                {
                    let rel_y = target_rect.y.saturating_sub(scroll_rect.y);
                    let next_y = rel_y.saturating_sub(scroll_rect.height / 2);
                    if let Some(scroll_node) = TuiDomMut(dom).tree_mut().node_mut(ancestor) {
                        let x = scroll_node.scroll_override.map_or(0, |(x, _)| x);
                        scroll_node.scroll_override = Some((x, next_y));
                        TuiDomMut(dom).tree_mut().mark_dirty();
                    }
                }
                break;
            }
            cursor = node.parent;
        }
    }
}
