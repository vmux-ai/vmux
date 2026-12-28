use std::any::Any;
use std::rc::Rc;

use crate::surface::{SURFACE_KEY_EVENT, SURFACE_PRESS_EVENT, SurfaceKeyEvent};
use bevy_app::{App, AppExit, Plugin};
use bevy_ecs::prelude::*;
use dioxus_core::{ElementId, Event};
use vmux_flex::Display;

use crate::tui::elements::{KEY_EVENT, ScrollWheelEvent};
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
    let no_mod = !key.modifiers.ctrl && !key.modifiers.alt && !key.modifiers.super_key;
    if no_mod
        && matches!(key.code, TuiKeyCode::Enter | TuiKeyCode::Char(' '))
        && let Some(focused) = dom.focused
        && modal.is_none_or(|m| dom.tree.is_descendant(focused, m))
        && let Some(press_target) =
            dom.tree
                .listener_target_within(Some(focused), modal, SURFACE_PRESS_EVENT)
    {
        let event = Event::new(Rc::new(()) as Rc<dyn Any>, false);
        dom.dom
            .runtime()
            .handle_event(SURFACE_PRESS_EVENT, event, press_target);
        return;
    }
    let any_key_target = |mut cursor: Option<ElementId>, boundary: Option<ElementId>| {
        while let Some(current) = cursor {
            let node = dom.tree.node(current)?;
            if node.listeners.contains(KEY_EVENT) || node.listeners.contains(SURFACE_KEY_EVENT) {
                return Some(current);
            }
            if boundary == Some(current) {
                return None;
            }
            cursor = node.parent;
        }
        None
    };
    let target = if let Some(modal) = modal {
        dom.focused
            .filter(|&id| dom.tree.is_descendant(id, modal))
            .and_then(|id| any_key_target(Some(id), Some(modal)))
            .or_else(|| any_key_target(Some(modal), Some(modal)))
            .or_else(|| {
                let mut stack = vec![modal];
                while let Some(id) = stack.pop() {
                    let Some(node) = dom.tree.node(id) else {
                        continue;
                    };
                    if node.placeholder || node.spec.style.display == Display::None {
                        continue;
                    }
                    if node.listeners.contains(KEY_EVENT)
                        || node.listeners.contains(SURFACE_KEY_EVENT)
                    {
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
            .and_then(|id| any_key_target(Some(id), None))
            .or_else(|| {
                dom.tree
                    .all_nodes()
                    .values()
                    .filter(|n| {
                        n.listeners.contains(KEY_EVENT) || n.listeners.contains(SURFACE_KEY_EVENT)
                    })
                    .max_by_key(|n| n.spec.style.z_index)
                    .map(|n| n.id)
            })
    };
    let Some(target) = target else {
        if !modal_open && key.is_ctrl_c() {
            exits.write(AppExit::Success);
        }
        return;
    };
    let Some(node) = dom.tree.node(target) else {
        return;
    };
    let has_legacy = node.listeners.contains(KEY_EVENT);
    let has_surface = node.listeners.contains(SURFACE_KEY_EVENT);
    if has_legacy {
        let event = Event::new(Rc::new(key) as Rc<dyn Any>, !modal_open);
        dom.dom.runtime().handle_event(KEY_EVENT, event, target);
    }
    if has_surface {
        let event = Event::new(
            Rc::new(SurfaceKeyEvent::from(key)) as Rc<dyn Any>,
            !modal_open,
        );
        dom.dom
            .runtime()
            .handle_event(SURFACE_KEY_EVENT, event, target);
    }
}
