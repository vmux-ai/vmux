use std::io::{self, Write};
use std::mem;

use bevy_ecs::prelude::{Entity, Query, With};
use vmux_flex::ComputedNode;

use crate::tui::dom::{Osc52Sequence, TuiDomTree, TuiEffect};
use crate::tui::elements::NodeKind;
use crate::tui::grid::CellRect;
use crate::tui::surface::{TuiDomStore, TuiPage};
use crate::tui::terminal::TerminalDriver;

use super::TuiNodeIndex;

pub(super) struct AppliedTuiEffects;

impl<'w, 's>
    From<(
        &Query<'w, 's, Entity, With<TuiPage>>,
        &mut TuiDomStore,
        &TuiNodeIndex,
        &Query<'w, 's, &ComputedNode>,
        Option<&TerminalDriver>,
    )> for AppliedTuiEffects
{
    fn from(
        (pages, store, index, computed, driver): (
            &Query<'w, 's, Entity, With<TuiPage>>,
            &mut TuiDomStore,
            &TuiNodeIndex,
            &Query<'w, 's, &ComputedNode>,
            Option<&TerminalDriver>,
        ),
    ) -> Self {
        let find_id = |tree: &TuiDomTree, id: &str| {
            tree.nodes
                .values()
                .find(|node| node.spec.id.as_deref() == Some(id))
                .map(|node| node.id)
        };
        for page in pages {
            let Some(dom) = store.pages.get_mut(&page) else {
                continue;
            };
            let effects = mem::take(&mut dom.host.state.borrow_mut().effects);
            for effect in effects {
                match effect {
                    TuiEffect::Focus(id) => {
                        if let Some(element) = find_id(&dom.tree, &id)
                            && dom.focused != Some(element)
                        {
                            dom.focused = Some(element);
                            dom.tree.dirty = true;
                        }
                    }
                    TuiEffect::ScrollTo { id, row } => {
                        if let Some(element) = find_id(&dom.tree, &id)
                            && let Some(node) = dom.tree.nodes.get_mut(&element)
                        {
                            let x = node.scroll_override.map_or(0, |(x, _)| x);
                            node.scroll_override = Some((x, row));
                            dom.tree.dirty = true;
                        }
                    }
                    TuiEffect::RevealFirst { ids, .. } => {
                        let _ = RevealedScrollTarget::from((
                            &mut dom.tree,
                            index,
                            computed,
                            page,
                            ids.as_slice(),
                        ));
                    }
                    TuiEffect::PlaceCaret { id, byte } => {
                        if let Some(element) = find_id(&dom.tree, &id)
                            && let Some(node) = dom.tree.nodes.get_mut(&element)
                        {
                            node.caret_override = Some(byte);
                            dom.tree.dirty = true;
                        }
                    }
                    TuiEffect::CaretToEnd(id) => {
                        if let Some(element) = find_id(&dom.tree, &id)
                            && let Some(node) = dom.tree.nodes.get_mut(&element)
                            && let NodeKind::TextInput { value, .. } = &node.spec.kind
                        {
                            node.caret_override = Some(value.len());
                            dom.tree.dirty = true;
                        }
                    }
                    TuiEffect::CopyClipboard(text) => {
                        if let Some(driver) = driver {
                            let sequence =
                                Osc52Sequence::from((text.as_str(), driver.options.tmux));
                            let mut stdout = io::stdout().lock();
                            let _ = stdout.write_all(sequence.0.as_bytes());
                            let _ = stdout.flush();
                        }
                    }
                }
            }
        }
        Self
    }
}

struct RevealedScrollTarget;

impl<'w, 's>
    From<(
        &mut TuiDomTree,
        &TuiNodeIndex,
        &Query<'w, 's, &ComputedNode>,
        Entity,
        &[String],
    )> for RevealedScrollTarget
{
    fn from(
        (tree, index, computed, page, ids): (
            &mut TuiDomTree,
            &TuiNodeIndex,
            &Query<'w, 's, &ComputedNode>,
            Entity,
            &[String],
        ),
    ) -> Self {
        let Some(target) = ids.iter().find_map(|id| {
            tree.nodes
                .values()
                .find(|node| node.spec.id.as_deref() == Some(id.as_str()))
                .map(|node| node.id)
        }) else {
            return Self;
        };
        let Some(target_entity) = index.entities.get(&(page, target)).copied() else {
            return Self;
        };
        let Ok(target_rect) = computed.get(target_entity).map(CellRect::from) else {
            return Self;
        };
        let mut cursor = tree.nodes.get(&target).and_then(|node| node.parent);
        while let Some(ancestor) = cursor {
            let Some(node) = tree.nodes.get(&ancestor) else {
                break;
            };
            if matches!(node.spec.kind, NodeKind::ScrollView { .. }) {
                let Some(scroll_entity) = index.entities.get(&(page, ancestor)).copied() else {
                    break;
                };
                if let Ok(scroll_rect) = computed.get(scroll_entity).map(CellRect::from) {
                    let rel_y = target_rect.y.saturating_sub(scroll_rect.y);
                    let next_y = rel_y.saturating_sub(scroll_rect.height / 2);
                    if let Some(scroll_node) = tree.nodes.get_mut(&ancestor) {
                        let x = scroll_node.scroll_override.map_or(0, |(x, _)| x);
                        scroll_node.scroll_override = Some((x, next_y));
                        tree.dirty = true;
                    }
                }
                break;
            }
            cursor = node.parent;
        }
        Self
    }
}
