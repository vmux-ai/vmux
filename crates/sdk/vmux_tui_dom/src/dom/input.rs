use std::rc::Rc;

use bevy_app::{App, AppExit, Plugin};
use bevy_ecs::prelude::*;
use dioxus_core::{ElementId, Event};

use crate::elements::{
    CHANGE_EVENT, KEY_EVENT, MOUSE_EVENT, NodeKind, SUBMIT_EVENT, ScrollWheelEvent,
    TextChangeEvent, WHEEL_EVENT,
};
use crate::input::{TuiKeyCode, TuiKeyEvent, TuiMouseEvent, TuiMouseKind};
use crate::surface::TuiDomStore;

use super::TuiDomMut;
use super::tree::TuiDomTreeMut;

pub(crate) struct DomInputPlugin;

impl Plugin for DomInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_key)
            .add_observer(on_text_key)
            .add_observer(on_text_change)
            .add_observer(on_fallback_key)
            .add_observer(on_paste)
            .add_observer(on_mouse)
            .add_observer(on_wheel);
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
    key: TuiKeyEvent,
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
    pub(crate) mouse: TuiMouseEvent,
}

#[derive(EntityEvent)]
pub(crate) struct DomWheelInput {
    #[event_target]
    pub(crate) page: Entity,
    pub(crate) target: ElementId,
    pub(crate) wheel: ScrollWheelEvent,
}

fn on_key(trigger: On<DomKeyInput>, store: NonSend<TuiDomStore>, mut commands: Commands) {
    let Some(dom) = store.pages.get(&trigger.page) else {
        return;
    };
    let modal = dom.tree.topmost_modal();
    if let Some(input_id) = dom.active_text_input(modal) {
        commands.trigger(DomTextKeyInput {
            page: trigger.page,
            input_id,
            key: trigger.key,
        });
    } else {
        commands.trigger(DomFallbackKeyInput {
            page: trigger.page,
            key: trigger.key,
        });
    }
}

fn on_text_key(trigger: On<DomTextKeyInput>, store: NonSend<TuiDomStore>, mut commands: Commands) {
    let Some(dom) = store.pages.get(&trigger.page) else {
        return;
    };
    let (key, input_id) = (trigger.key, trigger.input_id);
    let Some(node) = dom.tree.node(input_id) else {
        commands.trigger(DomFallbackKeyInput {
            page: trigger.page,
            key,
        });
        return;
    };
    let NodeKind::TextInput {
        value,
        caret,
        multiline,
        ..
    } = &node.spec.kind
    else {
        commands.trigger(DomFallbackKeyInput {
            page: trigger.page,
            key,
        });
        return;
    };
    let mut next = value.clone();
    let mut pos = node.caret_override.unwrap_or(*caret).min(next.len());
    while pos > 0 && !next.is_char_boundary(pos) {
        pos -= 1;
    }
    let has_mod = key.modifiers.ctrl || key.modifiers.alt || key.modifiers.super_key;
    let prev = next
        .get(..pos)
        .and_then(|prefix| prefix.char_indices().next_back())
        .map_or(0, |(idx, _)| idx);
    let after = next
        .get(pos..)
        .and_then(|suffix| suffix.chars().next())
        .map_or(next.len(), |ch| pos + ch.len_utf8());
    match key.code {
        TuiKeyCode::Esc if node.listeners.contains(KEY_EVENT) => {
            let event = Event::new(Rc::new(key) as Rc<dyn std::any::Any>, false);
            dom.dom.runtime().handle_event(KEY_EVENT, event, input_id);
            return;
        }
        TuiKeyCode::Enter if !*multiline || has_mod => {
            let event = Event::new(Rc::new(next) as Rc<dyn std::any::Any>, false);
            dom.dom
                .runtime()
                .handle_event(SUBMIT_EVENT, event, input_id);
            return;
        }
        TuiKeyCode::Enter => {
            next.insert(pos, '\n');
            pos += 1;
        }
        TuiKeyCode::Char(ch) if !has_mod => {
            next.insert(pos, ch);
            pos += ch.len_utf8();
        }
        TuiKeyCode::Backspace => {
            if pos == 0 {
                return;
            }
            next.drain(prev..pos);
            pos = prev;
        }
        TuiKeyCode::Delete if pos < next.len() => {
            next.drain(pos..after);
        }
        TuiKeyCode::Delete => {}
        TuiKeyCode::Left => pos = prev,
        TuiKeyCode::Right => pos = after,
        TuiKeyCode::Home => pos = 0,
        TuiKeyCode::End => pos = next.len(),
        _ => {
            commands.trigger(DomFallbackKeyInput {
                page: trigger.page,
                key,
            });
            return;
        }
    }
    commands.trigger(DomTextChanged {
        page: trigger.page,
        input_id,
        value: next,
        caret: pos,
    });
}

fn on_text_change(trigger: On<DomTextChanged>, mut store: NonSendMut<TuiDomStore>) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    if let Some(node) = TuiDomTreeMut(&mut dom.tree).node_mut(trigger.input_id) {
        if let NodeKind::TextInput { value, .. } = &mut node.spec.kind {
            *value = trigger.value.clone();
        }
        node.caret_override = Some(trigger.caret);
    }
    let payload = Rc::new(TextChangeEvent {
        value: trigger.value.clone(),
        caret: trigger.caret,
    }) as Rc<dyn std::any::Any>;
    dom.dom
        .runtime()
        .handle_event(CHANGE_EVENT, Event::new(payload, false), trigger.input_id);
    TuiDomTreeMut(&mut dom.tree).mark_dirty();
}

fn on_fallback_key(
    trigger: On<DomFallbackKeyInput>,
    mut store: NonSendMut<TuiDomStore>,
    mut exits: MessageWriter<AppExit>,
) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let key = trigger.key;
    let modal = dom.tree.topmost_modal();
    let modal_open = modal.is_some();
    let target = if let Some(modal) = modal {
        dom.focused
            .filter(|&id| dom.tree.is_descendant(id, modal))
            .and_then(|id| {
                dom.tree
                    .listener_target_within(Some(id), Some(modal), KEY_EVENT)
            })
            .or_else(|| {
                dom.tree
                    .listener_target_within(Some(modal), Some(modal), KEY_EVENT)
            })
            .or_else(|| {
                let mut stack = vec![modal];
                while let Some(id) = stack.pop() {
                    let Some(node) = dom.tree.node(id) else {
                        continue;
                    };
                    if node.placeholder || node.spec.style.display == vmux_flex::Display::None {
                        continue;
                    }
                    if node.listeners.contains(KEY_EVENT) {
                        return Some(id);
                    }
                    for &child in node.children.iter().rev() {
                        stack.push(child);
                    }
                }
                None
            })
    } else {
        dom.focused
            .and_then(|id| dom.tree.listener_target_within(Some(id), None, KEY_EVENT))
            .or_else(|| dom.tree.first_listener(KEY_EVENT))
    };
    let Some(target) = target else {
        if !modal_open && key.is_ctrl_c() {
            exits.write(AppExit::Success);
        }
        return;
    };
    let event = Event::new(Rc::new(key) as Rc<dyn std::any::Any>, !modal_open);
    dom.dom.runtime().handle_event(KEY_EVENT, event, target);
}

fn on_paste(trigger: On<DomPasteInput>, mut store: NonSendMut<TuiDomStore>) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let modal = dom.tree.topmost_modal();
    let Some(input_id) = dom.active_text_input(modal) else {
        return;
    };
    let Some(node) = dom.tree.node(input_id) else {
        return;
    };
    let NodeKind::TextInput {
        value,
        caret,
        multiline,
        ..
    } = &node.spec.kind
    else {
        return;
    };
    let mut next = value.clone();
    let mut insert_at = node.caret_override.unwrap_or(*caret).min(next.len());
    while insert_at > 0 && !next.is_char_boundary(insert_at) {
        insert_at -= 1;
    }
    let cleaned = if *multiline {
        trigger.pasted.clone()
    } else {
        trigger.pasted.replace(['\r', '\n'], " ")
    };
    next.insert_str(insert_at, &cleaned);
    let next_caret = insert_at + cleaned.len();
    if let Some(node) = TuiDomTreeMut(&mut dom.tree).node_mut(input_id) {
        if let NodeKind::TextInput { value, .. } = &mut node.spec.kind {
            *value = next.clone();
        }
        node.caret_override = Some(next_caret);
    }
    let event = Event::new(
        Rc::new(TextChangeEvent {
            value: next,
            caret: next_caret,
        }) as Rc<dyn std::any::Any>,
        false,
    );
    dom.dom
        .runtime()
        .handle_event(CHANGE_EVENT, event, input_id);
    TuiDomTreeMut(&mut dom.tree).mark_dirty();
}

fn on_mouse(trigger: On<DomMouseInput>, mut store: NonSendMut<TuiDomStore>) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let modal = dom.tree.topmost_modal();
    if modal.is_some_and(|m| !dom.tree.is_descendant(trigger.target, m)) {
        return;
    }
    if matches!(trigger.mouse.kind, TuiMouseKind::Down(_)) {
        let mut cursor = Some(trigger.target);
        let mut focusable = None;
        while let Some(id) = cursor {
            let Some(node) = dom.tree.node(id) else {
                break;
            };
            if node.spec.focusable {
                focusable = Some(id);
                break;
            }
            if modal == Some(id) {
                break;
            }
            cursor = node.parent;
        }
        if let Some(focusable) = focusable {
            TuiDomMut(dom).set_focused(Some(focusable));
        }
    }
    let Some(listener) = dom
        .tree
        .listener_target_within(Some(trigger.target), modal, MOUSE_EVENT)
    else {
        return;
    };
    let event = Event::new(
        Rc::new(trigger.mouse) as Rc<dyn std::any::Any>,
        modal.is_none(),
    );
    dom.dom.runtime().handle_event(MOUSE_EVENT, event, listener);
}

fn on_wheel(trigger: On<DomWheelInput>, mut store: NonSendMut<TuiDomStore>) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let modal = dom.tree.topmost_modal();
    if modal.is_some_and(|m| !dom.tree.is_descendant(trigger.target, m)) {
        return;
    }
    if let Some(node) = TuiDomTreeMut(&mut dom.tree).node_mut(trigger.target)
        && let NodeKind::ScrollView {
            scroll_x, scroll_y, ..
        } = node.spec.kind
    {
        let (cur_x, cur_y) = node.scroll_override.unwrap_or((scroll_x, scroll_y));
        let next_y = if trigger.wheel.delta_y < 0 {
            cur_y.saturating_sub(trigger.wheel.delta_y.unsigned_abs())
        } else {
            cur_y.saturating_add(trigger.wheel.delta_y as u16)
        };
        node.scroll_override = Some((cur_x, next_y));
        TuiDomTreeMut(&mut dom.tree).mark_dirty();
    }
    let Some(listener) = dom
        .tree
        .listener_target_within(Some(trigger.target), modal, WHEEL_EVENT)
    else {
        return;
    };
    let event = Event::new(
        Rc::new(trigger.wheel) as Rc<dyn std::any::Any>,
        modal.is_none(),
    );
    dom.dom.runtime().handle_event(WHEEL_EVENT, event, listener);
}
