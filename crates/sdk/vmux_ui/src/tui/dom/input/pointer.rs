use std::any::Any;
use std::rc::Rc;

use crate::surface::{
    SURFACE_POINTER_EVENT, SURFACE_PRESS_EVENT, SURFACE_WHEEL_EVENT, SurfacePointerEvent,
    SurfaceWheelEvent,
};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use dioxus_core::{ElementId, Event};

use crate::tui::elements::{MOUSE_EVENT, NodeKind, WHEEL_EVENT};
use crate::tui::input::{TuiMouseButton, TuiMouseKind};
use crate::tui::surface::TuiDomStore;

use super::{DomMouseInput, DomWheelInput};

pub(super) struct DomPointerInputPlugin;

impl Plugin for DomPointerInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_mouse).add_observer(on_wheel);
    }
}

fn on_mouse(trigger: On<DomMouseInput>, mut store: NonSendMut<TuiDomStore>) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let modal = trigger.modal;
    if let Some(m) = modal {
        let mut cur = Some(trigger.target);
        let mut inside = false;
        while let Some(c) = cur {
            if c == m {
                inside = true;
                break;
            }
            cur = dom.tree.nodes.get(&c).and_then(|n| n.parent);
        }
        if !inside {
            return;
        }
    }
    if matches!(trigger.mouse.kind, TuiMouseKind::Down(_)) {
        let mut cursor = Some(trigger.target);
        let mut focusable = None;
        while let Some(id) = cursor {
            let Some(node) = dom.tree.nodes.get(&id) else {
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
        if let Some(focusable) = focusable
            && dom.focused != Some(focusable)
        {
            dom.focused = Some(focusable);
            dom.tree.dirty = true;
        }
    }
    let find_listener = |mut cursor: Option<ElementId>, event_name: &'static str| {
        while let Some(current) = cursor {
            let node = dom.tree.nodes.get(&current)?;
            if node.listeners.contains(event_name) {
                return Some(current);
            }
            if modal == Some(current) {
                return None;
            }
            cursor = node.parent;
        }
        None
    };
    if matches!(trigger.mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left))
        && let Some(press_target) = find_listener(Some(trigger.target), SURFACE_PRESS_EVENT)
    {
        let event = Event::new(Rc::new(()) as Rc<dyn Any>, false);
        dom.dom
            .runtime()
            .handle_event(SURFACE_PRESS_EVENT, event, press_target);
    }
    if let Some(listener) = find_listener(Some(trigger.target), MOUSE_EVENT) {
        let event = Event::new(Rc::new(trigger.mouse) as Rc<dyn Any>, modal.is_none());
        dom.dom.runtime().handle_event(MOUSE_EVENT, event, listener);
    }
    if let Some(listener) = find_listener(Some(trigger.target), SURFACE_POINTER_EVENT)
        && let Ok(pointer) = SurfacePointerEvent::try_from(trigger.mouse)
    {
        let event = Event::new(Rc::new(pointer) as Rc<dyn Any>, modal.is_none());
        dom.dom
            .runtime()
            .handle_event(SURFACE_POINTER_EVENT, event, listener);
    }
}

fn on_wheel(trigger: On<DomWheelInput>, mut store: NonSendMut<TuiDomStore>) {
    let Some(dom) = store.pages.get_mut(&trigger.page) else {
        return;
    };
    let modal = trigger.modal;
    if let Some(m) = modal {
        let mut cur = Some(trigger.target);
        let mut inside = false;
        while let Some(c) = cur {
            if c == m {
                inside = true;
                break;
            }
            cur = dom.tree.nodes.get(&c).and_then(|n| n.parent);
        }
        if !inside {
            return;
        }
    }
    if let Some(node) = dom.tree.nodes.get_mut(&trigger.target)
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
        dom.tree.dirty = true;
    }
    let find_listener = |mut cursor: Option<ElementId>, event_name: &'static str| {
        while let Some(current) = cursor {
            let node = dom.tree.nodes.get(&current)?;
            if node.listeners.contains(event_name) {
                return Some(current);
            }
            if modal == Some(current) {
                return None;
            }
            cursor = node.parent;
        }
        None
    };
    if let Some(listener) = find_listener(Some(trigger.target), WHEEL_EVENT) {
        let event = Event::new(Rc::new(trigger.wheel) as Rc<dyn Any>, modal.is_none());
        dom.dom.runtime().handle_event(WHEEL_EVENT, event, listener);
    }
    if let Some(listener) = find_listener(Some(trigger.target), SURFACE_WHEEL_EVENT) {
        let event = Event::new(
            Rc::new(SurfaceWheelEvent::from(trigger.wheel)) as Rc<dyn Any>,
            modal.is_none(),
        );
        dom.dom
            .runtime()
            .handle_event(SURFACE_WHEEL_EVENT, event, listener);
    }
}
