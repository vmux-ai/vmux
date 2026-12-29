use std::rc::Rc;

use dioxus_core::{
    Attribute, AttributeValue, DynamicNode, Element, Event, ListenerCallback, Template,
    TemplateAttribute, TemplateNode, VNode,
};

use crate::tui::input::{TuiKeyEvent, TuiMouseEvent};
use crate::tui::style::TuiStyle;

pub const NODE_SPEC_ATTR: &str = "tui-spec";
pub const KEY_EVENT: &str = "key";
pub const MOUSE_EVENT: &str = "mouse";
pub const WHEEL_EVENT: &str = "wheel";
pub const CHANGE_EVENT: &str = "change";
pub const SUBMIT_EVENT: &str = "submit";
const KEY_ATTR: &str = "onkey";
const MOUSE_ATTR: &str = "onmouse";
const WHEEL_ATTR: &str = "onwheel";
const CHANGE_ATTR: &str = "onchange";
const SUBMIT_ATTR: &str = "onsubmit";

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Box,
    Text(String),
    ScrollView {
        scroll_x: u16,
        scroll_y: u16,
        scrollbar: bool,
    },
    TextInput {
        value: String,
        placeholder: String,
        caret: usize,
        multiline: bool,
        focused: bool,
    },
    Modal {
        backdrop: bool,
    },
    Rule {
        vertical: bool,
    },
    MatrixRain {
        tick: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeSpec {
    pub kind: NodeKind,
    pub id: Option<String>,
    pub focusable: bool,
    pub style: TuiStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChangeEvent {
    pub value: String,
    pub caret: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollWheelEvent {
    pub delta_y: i16,
    pub col: u16,
    pub row: u16,
}

static ELEMENT_TEMPLATE: Template = Template {
    roots: &[TemplateNode::Element {
        tag: "tui-node",
        namespace: None,
        attrs: &[
            TemplateAttribute::Dynamic { id: 0 },
            TemplateAttribute::Dynamic { id: 1 },
            TemplateAttribute::Dynamic { id: 2 },
            TemplateAttribute::Dynamic { id: 3 },
            TemplateAttribute::Dynamic { id: 4 },
            TemplateAttribute::Dynamic { id: 5 },
        ],
        children: &[TemplateNode::Dynamic { id: 0 }],
    }],
    node_paths: &[&[0, 0]],
    attr_paths: &[&[0], &[0], &[0], &[0], &[0], &[0]],
};

#[derive(Default)]
pub struct NodeListeners {
    pub on_key: Option<ListenerCallback>,
    pub on_mouse: Option<ListenerCallback>,
    pub on_wheel: Option<ListenerCallback>,
    pub on_change: Option<ListenerCallback>,
    pub on_submit: Option<ListenerCallback>,
}

impl NodeListeners {
    pub fn key(callback: impl FnMut(Event<TuiKeyEvent>) + 'static) -> ListenerCallback {
        ListenerCallback::new(callback).erase()
    }

    pub fn mouse(callback: impl FnMut(Event<TuiMouseEvent>) + 'static) -> ListenerCallback {
        ListenerCallback::new(callback).erase()
    }

    pub fn wheel(callback: impl FnMut(Event<ScrollWheelEvent>) + 'static) -> ListenerCallback {
        ListenerCallback::new(callback).erase()
    }

    pub fn change(callback: impl FnMut(Event<TextChangeEvent>) + 'static) -> ListenerCallback {
        ListenerCallback::new(callback).erase()
    }

    pub fn submit(callback: impl FnMut(Event<String>) + 'static) -> ListenerCallback {
        ListenerCallback::new(callback).erase()
    }
}

impl NodeSpec {
    pub fn build(spec: Self, listeners: NodeListeners, children: Option<Element>) -> VNode {
        let attrs: Box<[Box<[Attribute]>]> = Box::new([
            Box::new([Attribute::new(
                NODE_SPEC_ATTR,
                AttributeValue::Any(Rc::new(spec)),
                None,
                false,
            )]),
            Box::new([Attribute::new(
                KEY_ATTR,
                listeners
                    .on_key
                    .map_or(AttributeValue::None, AttributeValue::Listener),
                None,
                false,
            )]),
            Box::new([Attribute::new(
                MOUSE_ATTR,
                listeners
                    .on_mouse
                    .map_or(AttributeValue::None, AttributeValue::Listener),
                None,
                false,
            )]),
            Box::new([Attribute::new(
                WHEEL_ATTR,
                listeners
                    .on_wheel
                    .map_or(AttributeValue::None, AttributeValue::Listener),
                None,
                false,
            )]),
            Box::new([Attribute::new(
                CHANGE_ATTR,
                listeners
                    .on_change
                    .map_or(AttributeValue::None, AttributeValue::Listener),
                None,
                false,
            )]),
            Box::new([Attribute::new(
                SUBMIT_ATTR,
                listeners
                    .on_submit
                    .map_or(AttributeValue::None, AttributeValue::Listener),
                None,
                false,
            )]),
        ]);
        let child = match children {
            Some(Ok(node)) => DynamicNode::Fragment(vec![node]),
            _ => DynamicNode::Placeholder(Default::default()),
        };
        VNode::new(None, ELEMENT_TEMPLATE, Box::new([child]), attrs)
    }
}
