use std::any::Any;
use std::rc::Rc;

use crate::surface::{
    SURFACE_CHANGE_EVENT, SURFACE_KEY_EVENT, SURFACE_SUBMIT_EVENT, SurfaceKeyEvent,
    SurfaceTextChange,
};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use dioxus_core::{ElementId, Event};
use vmux_flex::Display;

use crate::tui::elements::{CHANGE_EVENT, KEY_EVENT, NodeKind, SUBMIT_EVENT, TextChangeEvent};
use crate::tui::input::TuiKeyCode;
use crate::tui::surface::TuiDomStore;

use super::super::tree::TuiDomTreeMut;
use super::{
    DomFallbackKeyInput, DomPasteInput, DomTextChanged, DomTextKeyInput, DomTextSubmitted,
};

pub(super) struct DomTextInputPlugin;

impl Plugin for DomTextInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_key)
            .add_observer(on_submit)
            .add_observer(on_change)
            .add_observer(on_paste);
    }
}

fn on_key(trigger: On<DomTextKeyInput>, store: NonSend<TuiDomStore>, mut commands: Commands) {
    let Some(dom) = store.pages.get(&trigger.page) else {
        return;
    };
    let (key, input_id) = (trigger.key, trigger.input_id);
    let Some((node, value, caret, multiline)) = dom.tree.node(input_id).and_then(|node| {
        if let NodeKind::TextInput {
            value,
            caret,
            multiline,
            ..
        } = &node.spec.kind
        {
            Some((node, value, *caret, *multiline))
        } else {
            None
        }
    }) else {
        commands.trigger(DomFallbackKeyInput {
            page: trigger.page,
            modal: trigger.modal,
            key,
        });
        return;
    };
    let mut next = value.clone();
    let mut pos = node.caret_override.unwrap_or(caret).min(next.len());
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
        TuiKeyCode::Esc
            if node.listeners.contains(KEY_EVENT) || node.listeners.contains(SURFACE_KEY_EVENT) =>
        {
            let rt = dom.dom.runtime();
            if node.listeners.contains(KEY_EVENT) {
                let ev = Event::new(Rc::new(key) as Rc<dyn Any>, false);
                rt.handle_event(KEY_EVENT, ev, input_id);
            }
            if node.listeners.contains(SURFACE_KEY_EVENT) {
                let ev = Event::new(Rc::new(SurfaceKeyEvent::from(key)) as Rc<dyn Any>, false);
                rt.handle_event(SURFACE_KEY_EVENT, ev, input_id);
            }
            return;
        }
        TuiKeyCode::Enter if !multiline || has_mod => {
            commands.trigger(DomTextSubmitted {
                page: trigger.page,
                input_id,
                value: next,
            });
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
        TuiKeyCode::Backspace if pos == 0 => return,
        TuiKeyCode::Backspace => {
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
                modal: trigger.modal,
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

fn on_submit(trigger: On<DomTextSubmitted>, store: NonSend<TuiDomStore>) {
    let Some(dom) = store.pages.get(&trigger.page) else {
        return;
    };
    let Some(node) = dom.tree.node(trigger.input_id) else {
        return;
    };
    let rt = dom.dom.runtime();
    if node.listeners.contains(SUBMIT_EVENT) {
        let event = Event::new(Rc::new(trigger.value.clone()) as Rc<dyn Any>, false);
        rt.handle_event(SUBMIT_EVENT, event, trigger.input_id);
    }
    if node.listeners.contains(SURFACE_SUBMIT_EVENT) {
        let event = Event::new(Rc::new(trigger.value.clone()) as Rc<dyn Any>, false);
        rt.handle_event(SURFACE_SUBMIT_EVENT, event, trigger.input_id);
    }
}

fn on_change(trigger: On<DomTextChanged>, mut store: NonSendMut<TuiDomStore>) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let mut has_legacy = false;
    let mut has_surface = false;
    if let Some(node) = dom.tree.nodes.get_mut(&trigger.input_id) {
        if let NodeKind::TextInput { value, .. } = &mut node.spec.kind {
            *value = trigger.value.clone();
        }
        node.caret_override = Some(trigger.caret);
        has_legacy = node.listeners.contains(CHANGE_EVENT);
        has_surface = node.listeners.contains(SURFACE_CHANGE_EVENT);
    }
    if has_legacy {
        let payload = Rc::new(TextChangeEvent {
            value: trigger.value.clone(),
            caret: trigger.caret,
        }) as Rc<dyn Any>;
        dom.dom
            .runtime()
            .handle_event(CHANGE_EVENT, Event::new(payload, false), trigger.input_id);
    }
    if has_surface {
        let payload = Rc::new(SurfaceTextChange {
            value: trigger.value.clone(),
            caret: trigger.caret,
        }) as Rc<dyn Any>;
        dom.dom.runtime().handle_event(
            SURFACE_CHANGE_EVENT,
            Event::new(payload, false),
            trigger.input_id,
        );
    }
    TuiDomTreeMut(&mut dom.tree).mark_dirty();
}

fn on_paste(trigger: On<DomPasteInput>, store: NonSend<TuiDomStore>, mut commands: Commands) {
    let Some(dom) = store.pages.get(&trigger.page) else {
        return;
    };
    let mut best: Option<(i32, ElementId)> = None;
    let mut stack = vec![(ElementId(0), 0i32)];
    while let Some((id, base_z)) = stack.pop() {
        let Some(node) = dom.tree.node(id) else {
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
            .filter_map(|&child_id| Some((dom.tree.node(child_id)?.spec.style.z_index, child_id)))
            .collect();
        ordered.sort_by_key(|&(child_z, _)| child_z);
        for (_, child_id) in ordered.into_iter().rev() {
            stack.push((child_id, z));
        }
    }
    let modal = best.map(|(_, id)| id);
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
    commands.trigger(DomTextChanged {
        page: trigger.page,
        input_id,
        value: next,
        caret: next_caret,
    });
}
