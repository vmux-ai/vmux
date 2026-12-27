use std::rc::Rc;

use dioxus::core::{
    Attribute, AttributeValue, DynamicNode, Element, Event, ListenerCallback, Template,
    TemplateAttribute, TemplateNode, VNode,
};
use dioxus::prelude::EventHandler;

use super::events::{SurfaceKeyEvent, SurfacePointerEvent, SurfaceTextChange, SurfaceWheelEvent};
use super::spec::SurfaceNodeSpec;

pub const SURFACE_SPEC_ATTR: &str = "vmux-surface-spec";
pub const SURFACE_KEY_EVENT: &str = "surfacekey";
pub const SURFACE_POINTER_EVENT: &str = "surfacepointer";
pub const SURFACE_WHEEL_EVENT: &str = "surfacewheel";
pub const SURFACE_CHANGE_EVENT: &str = "surfacechange";
pub const SURFACE_SUBMIT_EVENT: &str = "surfacesubmit";
pub const SURFACE_PRESS_EVENT: &str = "surfacepress";
const SURFACE_KEY_ATTR: &str = "onsurfacekey";
const SURFACE_POINTER_ATTR: &str = "onsurfacepointer";
const SURFACE_WHEEL_ATTR: &str = "onsurfacewheel";
const SURFACE_CHANGE_ATTR: &str = "onsurfacechange";
const SURFACE_SUBMIT_ATTR: &str = "onsurfacesubmit";
const SURFACE_PRESS_ATTR: &str = "onsurfacepress";

static SURFACE_TEMPLATE: Template = Template {
    roots: &[TemplateNode::Element {
        tag: "vmux-surface",
        namespace: None,
        attrs: &[
            TemplateAttribute::Dynamic { id: 0 },
            TemplateAttribute::Dynamic { id: 1 },
            TemplateAttribute::Dynamic { id: 2 },
            TemplateAttribute::Dynamic { id: 3 },
            TemplateAttribute::Dynamic { id: 4 },
            TemplateAttribute::Dynamic { id: 5 },
            TemplateAttribute::Dynamic { id: 6 },
        ],
        children: &[TemplateNode::Dynamic { id: 0 }],
    }],
    node_paths: &[&[0, 0]],
    attr_paths: &[&[0], &[0], &[0], &[0], &[0], &[0], &[0]],
};

pub struct SurfaceListener(pub ListenerCallback);

impl From<EventHandler<SurfaceKeyEvent>> for SurfaceListener {
    fn from(handler: EventHandler<SurfaceKeyEvent>) -> Self {
        Self(
            ListenerCallback::new(move |event: Event<SurfaceKeyEvent>| {
                handler.call((*event.data()).clone());
            })
            .erase(),
        )
    }
}

impl From<EventHandler<SurfacePointerEvent>> for SurfaceListener {
    fn from(handler: EventHandler<SurfacePointerEvent>) -> Self {
        Self(
            ListenerCallback::new(move |event: Event<SurfacePointerEvent>| {
                handler.call(*event.data());
            })
            .erase(),
        )
    }
}

impl From<EventHandler<SurfaceWheelEvent>> for SurfaceListener {
    fn from(handler: EventHandler<SurfaceWheelEvent>) -> Self {
        Self(
            ListenerCallback::new(move |event: Event<SurfaceWheelEvent>| {
                handler.call(*event.data());
            })
            .erase(),
        )
    }
}

impl From<EventHandler<SurfaceTextChange>> for SurfaceListener {
    fn from(handler: EventHandler<SurfaceTextChange>) -> Self {
        Self(
            ListenerCallback::new(move |event: Event<SurfaceTextChange>| {
                handler.call((*event.data()).clone());
            })
            .erase(),
        )
    }
}

impl From<EventHandler<String>> for SurfaceListener {
    fn from(handler: EventHandler<String>) -> Self {
        Self(
            ListenerCallback::new(move |event: Event<String>| {
                handler.call((*event.data()).clone());
            })
            .erase(),
        )
    }
}

impl From<EventHandler<()>> for SurfaceListener {
    fn from(handler: EventHandler<()>) -> Self {
        Self(
            ListenerCallback::new(move |_event: Event<()>| {
                handler.call(());
            })
            .erase(),
        )
    }
}

#[derive(Default)]
pub struct SurfaceListeners {
    pub on_key: Option<ListenerCallback>,
    pub on_pointer: Option<ListenerCallback>,
    pub on_wheel: Option<ListenerCallback>,
    pub on_change: Option<ListenerCallback>,
    pub on_submit: Option<ListenerCallback>,
    pub on_press: Option<ListenerCallback>,
}

pub struct SurfaceElement {
    pub spec: SurfaceNodeSpec,
    pub listeners: SurfaceListeners,
    pub children: Option<Element>,
}

impl From<SurfaceElement> for VNode {
    fn from(element: SurfaceElement) -> Self {
        let listener_attr =
            |name: &'static str, callback: Option<ListenerCallback>| -> Box<[Attribute]> {
                match callback {
                    Some(callback) => Box::new([Attribute::new(
                        name,
                        AttributeValue::Listener(callback),
                        None,
                        false,
                    )]),
                    None => Box::new([Attribute::new(name, AttributeValue::None, None, false)]),
                }
            };
        let attrs: Box<[Box<[Attribute]>]> = Box::new([
            Box::new([Attribute::new(
                SURFACE_SPEC_ATTR,
                AttributeValue::Any(Rc::new(element.spec)),
                None,
                false,
            )]),
            listener_attr(SURFACE_KEY_ATTR, element.listeners.on_key),
            listener_attr(SURFACE_POINTER_ATTR, element.listeners.on_pointer),
            listener_attr(SURFACE_WHEEL_ATTR, element.listeners.on_wheel),
            listener_attr(SURFACE_CHANGE_ATTR, element.listeners.on_change),
            listener_attr(SURFACE_SUBMIT_ATTR, element.listeners.on_submit),
            listener_attr(SURFACE_PRESS_ATTR, element.listeners.on_press),
        ]);
        let child = match element.children {
            Some(Ok(node)) => DynamicNode::Fragment(vec![node]),
            _ => DynamicNode::Placeholder(Default::default()),
        };
        Self::new(None, SURFACE_TEMPLATE, Box::new([child]), attrs)
    }
}
