use std::any::Any;
use std::collections::HashSet;
use std::iter;
use std::rc::Rc;

use crate::surface::{SURFACE_KEY_EVENT, SURFACE_PRESS_EVENT, SurfaceKeyEvent};
use bevy_app::{App, AppExit, Plugin};
use bevy_ecs::prelude::*;
use dioxus_core::{ElementId, Event};
use vmux_flex::Display;

use crate::tui::elements::{KEY_EVENT, NodeKind, ScrollWheelEvent};
use crate::tui::input::{TuiKeyCode, TuiKeyEvent, TuiMouseEvent};
use crate::tui::surface::TuiDomStore;

mod pointer;
mod text;

pub(crate) struct DomInputPlugin;

impl Plugin for DomInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((text::DomTextInputPlugin, pointer::DomPointerInputPlugin))
            .add_observer(on_key)
            .add_observer(on_fallback_key);
    }
}

#[derive(EntityEvent)]
pub(crate) struct DomKeyInput {
    #[event_target]
    pub(crate) page: Entity,
    pub(crate) key: TuiKeyEvent,
}

#[derive(EntityEvent)]
struct DomTextKeyInput {
    #[event_target]
    page: Entity,
    input_id: ElementId,
    modal: Option<ElementId>,
    key: TuiKeyEvent,
}

#[derive(EntityEvent)]
struct DomTextSubmitted {
    #[event_target]
    page: Entity,
    input_id: ElementId,
    value: String,
}

#[derive(EntityEvent)]
struct DomTextChanged {
    #[event_target]
    page: Entity,
    input_id: ElementId,
    value: String,
    caret: usize,
}

#[derive(EntityEvent)]
struct DomFallbackKeyInput {
    #[event_target]
    page: Entity,
    modal: Option<ElementId>,
    key: TuiKeyEvent,
}

#[derive(EntityEvent)]
pub(crate) struct DomPasteInput {
    #[event_target]
    pub(crate) page: Entity,
    pub(crate) pasted: String,
}

#[derive(EntityEvent)]
pub(crate) struct DomMouseInput {
    #[event_target]
    pub(crate) page: Entity,
    pub(crate) target: ElementId,
    pub(crate) modal: Option<ElementId>,
    pub(crate) mouse: TuiMouseEvent,
}

#[derive(EntityEvent)]
pub(crate) struct DomWheelInput {
    #[event_target]
    pub(crate) page: Entity,
    pub(crate) target: ElementId,
    pub(crate) modal: Option<ElementId>,
    pub(crate) wheel: ScrollWheelEvent,
}

fn on_key(trigger: On<DomKeyInput>, store: NonSend<TuiDomStore>, mut commands: Commands) {
    let Some(dom) = store.pages.get(&trigger.page) else {
        return;
    };
    let mut best: Option<(i32, ElementId)> = None;
    let mut stack = vec![(ElementId(0), 0i32)];
    while let Some((id, base_z)) = stack.pop() {
        let Some(node) = dom.tree.nodes.get(&id) else {
            continue;
        };
        if node.placeholder || node.spec.style.display == Display::None {
            continue;
        }
        let z = base_z.saturating_add(node.spec.style.z_index);
        if matches!(node.spec.kind, NodeKind::Modal { .. })
            && best.is_none_or(|(best_z, _)| z >= best_z)
        {
            best = Some((z, id));
        }
        let mut ordered: Vec<(i32, ElementId)> = node
            .children
            .iter()
            .filter_map(|&child_id| {
                Some((dom.tree.nodes.get(&child_id)?.spec.style.z_index, child_id))
            })
            .collect();
        ordered.sort_by_key(|&(child_z, _)| child_z);
        for (_, child_id) in ordered.into_iter().rev() {
            stack.push((child_id, z));
        }
    }
    let modal = best.map(|(_, id)| id);
    let in_scope = |id: ElementId| {
        modal.is_none_or(|m| {
            let mut cursor = Some(id);
            while let Some(current) = cursor {
                if current == m {
                    return true;
                }
                cursor = dom.tree.nodes.get(&current).and_then(|n| n.parent);
            }
            false
        })
    };
    let mut active_input = None;
    let mut focus_blocks = false;
    if let Some(id) = dom.focused
        && in_scope(id)
        && let Some(node) = dom.tree.nodes.get(&id)
    {
        if matches!(node.spec.kind, NodeKind::TextInput { .. }) {
            active_input = Some(id);
        } else if node.spec.focusable && !matches!(node.spec.kind, NodeKind::Modal { .. }) {
            focus_blocks = true;
        }
    }
    if active_input.is_none() && !focus_blocks {
        let mut scan = vec![ElementId(0)];
        while let Some(id) = scan.pop() {
            let Some(node) = dom.tree.nodes.get(&id) else {
                continue;
            };
            if matches!(node.spec.kind, NodeKind::TextInput { focused: true, .. }) && in_scope(id) {
                active_input = Some(id);
                break;
            }
            for &child in node.children.iter().rev() {
                scan.push(child);
            }
        }
    }
    if let Some(input_id) = active_input {
        commands.trigger(DomTextKeyInput {
            page: trigger.page,
            input_id,
            modal,
            key: trigger.key,
        });
    } else {
        commands.trigger(DomFallbackKeyInput {
            page: trigger.page,
            modal,
            key: trigger.key,
        });
    }
}

fn on_fallback_key(
    trigger: On<DomFallbackKeyInput>,
    mut store: NonSendMut<TuiDomStore>,
    mut exits: MessageWriter<AppExit>,
) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let (key, modal) = (trigger.key, trigger.modal);
    let nodes = &dom.tree.nodes;
    let is_descendant = |id: ElementId, ancestor: ElementId| {
        iter::successors(Some(id), |c| nodes.get(c).and_then(|n| n.parent)).any(|c| c == ancestor)
    };
    let find_target = |mut cur: Option<ElementId>,
                       boundary: Option<ElementId>,
                       pred: fn(&HashSet<&'static str>) -> bool| {
        while let Some(id) = cur {
            let node = nodes.get(&id)?;
            if pred(&node.listeners) {
                return Some(id);
            }
            cur = (boundary != Some(id)).then_some(node.parent).flatten();
        }
        None
    };
    let no_mod = !key.modifiers.ctrl && !key.modifiers.alt && !key.modifiers.super_key;
    if no_mod
        && matches!(key.code, TuiKeyCode::Enter | TuiKeyCode::Char(' '))
        && let Some(focused) = dom
            .focused
            .filter(|&f| modal.is_none_or(|m| is_descendant(f, m)))
        && let Some(target) = find_target(Some(focused), modal, |l| l.contains(SURFACE_PRESS_EVENT))
    {
        let ev = Event::new(Rc::new(()) as Rc<dyn Any>, false);
        dom.dom
            .runtime()
            .handle_event(SURFACE_PRESS_EVENT, ev, target);
        return;
    }
    let has_key =
        |l: &HashSet<&'static str>| l.contains(KEY_EVENT) || l.contains(SURFACE_KEY_EVENT);
    let target = match modal {
        Some(m) => dom
            .focused
            .filter(|&id| is_descendant(id, m))
            .and_then(|id| find_target(Some(id), Some(m), has_key))
            .or_else(|| find_target(Some(m), Some(m), has_key))
            .or_else(|| {
                let mut stack = vec![m];
                while let Some(id) = stack.pop() {
                    let Some(node) = nodes
                        .get(&id)
                        .filter(|n| !n.placeholder && n.spec.style.display != Display::None)
                    else {
                        continue;
                    };
                    if has_key(&node.listeners) {
                        return Some(id);
                    }
                    stack.extend(node.children.iter().rev().copied());
                }
                None
            }),
        None => dom
            .focused
            .and_then(|id| find_target(Some(id), None, has_key))
            .or_else(|| {
                nodes
                    .values()
                    .filter(|n| has_key(&n.listeners))
                    .max_by_key(|n| n.spec.style.z_index)
                    .map(|n| n.id)
            }),
    };
    let Some(target) = target else {
        if modal.is_none() && key.modifiers.ctrl && matches!(key.code, TuiKeyCode::Char('c' | 'C'))
        {
            exits.write(AppExit::Success);
        }
        return;
    };
    let Some(node) = nodes.get(&target) else {
        return;
    };
    let (legacy, surface) = (
        node.listeners.contains(KEY_EVENT),
        node.listeners.contains(SURFACE_KEY_EVENT),
    );
    let (bubbles, rt) = (modal.is_none(), dom.dom.runtime());
    if legacy {
        let ev = Event::new(Rc::new(key) as Rc<dyn Any>, bubbles);
        rt.handle_event(KEY_EVENT, ev, target);
    }
    if surface {
        let ev = Event::new(Rc::new(SurfaceKeyEvent::from(key)) as Rc<dyn Any>, bubbles);
        rt.handle_event(SURFACE_KEY_EVENT, ev, target);
    }
}
