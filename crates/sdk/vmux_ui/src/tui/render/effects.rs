use std::io::{self, Write};
use std::mem;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::{Entity, IntoScheduleConfigs, NonSend, NonSendMut, Query, Res, With};
use vmux_flex::ComputedNode;

use crate::tui::dom::{Osc52Sequence, TuiDomTree, TuiEffect};
use crate::tui::elements::NodeKind;
use crate::tui::grid::CellRect;
use crate::tui::surface::{TuiDomStore, TuiPage};
use crate::tui::terminal::TerminalDriver;

use super::{TuiNodeIndex, TuiRenderSet};

pub(super) struct TuiEffectsPlugin;

impl Plugin for TuiEffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, apply.in_set(TuiRenderSet::ApplyEffects));
    }
}

fn apply(
    pages: Query<Entity, With<TuiPage>>,
    mut store: NonSendMut<TuiDomStore>,
    index: Res<TuiNodeIndex>,
    computed: Query<&ComputedNode>,
    driver: Option<NonSend<TerminalDriver>>,
) {
    let find_id = |tree: &TuiDomTree, id: &str| {
        tree.nodes
            .values()
            .find(|node| node.spec.id.as_deref() == Some(id))
            .map(|node| node.id)
    };
    for page in &pages {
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
                    let Some(target) = ids.iter().find_map(|id| find_id(&dom.tree, id)) else {
                        continue;
                    };
                    let Some(target_entity) = index.entities.get(&(page, target)).copied() else {
                        continue;
                    };
                    let Ok(target_rect) = computed.get(target_entity).map(CellRect::from) else {
                        continue;
                    };
                    let mut cursor = dom.tree.nodes.get(&target).and_then(|node| node.parent);
                    while let Some(ancestor) = cursor {
                        let Some(node) = dom.tree.nodes.get(&ancestor) else {
                            break;
                        };
                        if matches!(node.spec.kind, NodeKind::ScrollView { .. }) {
                            let Some(scroll_entity) =
                                index.entities.get(&(page, ancestor)).copied()
                            else {
                                break;
                            };
                            if let Ok(scroll_rect) = computed.get(scroll_entity).map(CellRect::from)
                            {
                                let rel_y = target_rect.y.saturating_sub(scroll_rect.y);
                                let next_y = rel_y.saturating_sub(scroll_rect.height / 2);
                                if let Some(scroll_node) = dom.tree.nodes.get_mut(&ancestor) {
                                    let x = scroll_node.scroll_override.map_or(0, |(x, _)| x);
                                    scroll_node.scroll_override = Some((x, next_y));
                                    dom.tree.dirty = true;
                                }
                            }
                            break;
                        }
                        cursor = node.parent;
                    }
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
                    if let Some(driver) = driver.as_deref() {
                        let sequence = Osc52Sequence::from((text.as_str(), driver.options.tmux));
                        let mut stdout = io::stdout().lock();
                        let _ = stdout.write_all(sequence.0.as_bytes());
                        let _ = stdout.flush();
                    }
                }
            }
        }
    }
}
