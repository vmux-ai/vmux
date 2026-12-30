#![allow(non_snake_case)]

use dioxus::prelude::*;
use dioxus_core::ListenerCallback;
use vmux_flex::{AlignItems, Direction, Display, JustifyContent, PositionType, Val};

use crate::tui::elements::{NodeKind, NodeListeners, NodeSpec, ScrollWheelEvent, TextChangeEvent};
use crate::tui::input::{TuiKeyEvent, TuiMouseEvent};
use crate::tui::style::{
    BorderStyle, CellModifiers, CellStyle, Color, EdgeInsets, Overflow, TextWrap, TuiStyle,
};

#[component]
pub fn View(
    #[props(default)] id: Option<String>,
    #[props(default)] direction: Direction,
    #[props(default)] width: Val,
    #[props(default)] height: Val,
    #[props(default)] min_width: Val,
    #[props(default)] min_height: Val,
    #[props(default)] flex_grow: f32,
    #[props(default = 1.0)] flex_shrink: f32,
    #[props(default)] padding: EdgeInsets,
    #[props(default)] row_gap: u16,
    #[props(default)] column_gap: u16,
    #[props(default = AlignItems::Stretch)] align_items: AlignItems,
    #[props(default)] justify_content: JustifyContent,
    #[props(default)] border: BorderStyle,
    #[props(default)] border_color: Color,
    #[props(default)] bg: Color,
    #[props(default)] fg: Color,
    #[props(default)] overflow: Overflow,
    #[props(default)] z_index: i32,
    #[props(default)] focusable: bool,
    #[props(default)] on_key: Option<EventHandler<TuiKeyEvent>>,
    #[props(default)] on_mouse: Option<EventHandler<TuiMouseEvent>>,
    #[props(default)] on_wheel: Option<EventHandler<ScrollWheelEvent>>,
    #[props(default)] children: Element,
) -> Element {
    let style = TuiStyle {
        display: Display::Flex,
        direction,
        width,
        height,
        min_width,
        min_height,
        flex_grow,
        flex_shrink,
        padding,
        row_gap,
        column_gap,
        align_items,
        justify_content,
        border,
        border_color,
        cell: CellStyle {
            fg,
            bg,
            ..CellStyle::default()
        },
        overflow,
        z_index,
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::Box,
            id,
            focusable,
            style,
        },
        on_key: on_key.map(|handler| {
            ListenerCallback::new(move |event: Event<TuiKeyEvent>| handler.call(*event.data()))
                .erase()
        }),
        on_mouse: on_mouse.map(|handler| {
            ListenerCallback::new(move |event: Event<TuiMouseEvent>| handler.call(*event.data()))
                .erase()
        }),
        on_wheel: on_wheel.map(|handler| {
            ListenerCallback::new(move |event: Event<ScrollWheelEvent>| handler.call(*event.data()))
                .erase()
        }),
        children: Some(children),
        ..NodeListeners::default()
    }
    .into())
}

#[component]
pub fn Text(
    text: String,
    #[props(default)] id: Option<String>,
    #[props(default)] fg: Color,
    #[props(default)] bg: Color,
    #[props(default)] bold: bool,
    #[props(default)] dim: bool,
    #[props(default)] italic: bool,
    #[props(default)] underline: bool,
    #[props(default)] strikethrough: bool,
    #[props(default)] reverse: bool,
    #[props(default)] wrap: TextWrap,
    #[props(default)] width: Val,
    #[props(default)] height: Val,
    #[props(default)] flex_grow: f32,
) -> Element {
    let style = TuiStyle {
        width,
        height,
        flex_grow,
        flex_shrink: 0.0,
        wrap,
        cell: CellStyle {
            fg,
            bg,
            modifiers: CellModifiers {
                bold,
                dim,
                italic,
                underline,
                strikethrough,
                reverse,
            },
        },
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::Text(text),
            id,
            focusable: false,
            style,
        },
        ..NodeListeners::default()
    }
    .into())
}

#[component]
pub fn ScrollView(
    #[props(default)] id: Option<String>,
    #[props(default)] width: Val,
    #[props(default)] height: Val,
    #[props(default = 1.0)] flex_grow: f32,
    #[props(default)] scroll_x: u16,
    #[props(default)] scroll_y: u16,
    #[props(default = true)] scrollbar: bool,
    #[props(default)] border: BorderStyle,
    #[props(default)] border_color: Color,
    #[props(default)] bg: Color,
    #[props(default)] fg: Color,
    #[props(default)] on_wheel: Option<EventHandler<ScrollWheelEvent>>,
    #[props(default)] children: Element,
) -> Element {
    let style = TuiStyle {
        direction: Direction::Column,
        width,
        height,
        flex_grow,
        border,
        border_color,
        cell: CellStyle {
            fg,
            bg,
            ..CellStyle::default()
        },
        overflow: Overflow::Scroll,
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::ScrollView {
                scroll_x,
                scroll_y,
                scrollbar,
            },
            id,
            focusable: false,
            style,
        },
        on_wheel: on_wheel.map(|handler| {
            ListenerCallback::new(move |event: Event<ScrollWheelEvent>| handler.call(*event.data()))
                .erase()
        }),
        children: Some(children),
        ..NodeListeners::default()
    }
    .into())
}

#[component]
pub fn TextInput(
    value: String,
    #[props(default)] id: Option<String>,
    #[props(default)] placeholder: String,
    #[props(default)] caret: Option<usize>,
    #[props(default)] multiline: bool,
    #[props(default)] focused: bool,
    #[props(default)] width: Val,
    #[props(default = Val::Px(1.0))] height: Val,
    #[props(default)] border: BorderStyle,
    #[props(default)] border_color: Color,
    #[props(default)] fg: Color,
    #[props(default)] bg: Color,
    #[props(default)] on_change: Option<EventHandler<TextChangeEvent>>,
    #[props(default)] on_submit: Option<EventHandler<String>>,
    #[props(default)] on_key: Option<EventHandler<TuiKeyEvent>>,
) -> Element {
    let caret = caret.unwrap_or(value.len()).min(value.len());
    let style = TuiStyle {
        width,
        height,
        flex_shrink: 0.0,
        border,
        border_color,
        cell: CellStyle {
            fg,
            bg,
            ..CellStyle::default()
        },
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::TextInput {
                value,
                placeholder,
                caret,
                multiline,
                focused,
            },
            id,
            focusable: true,
            style,
        },
        on_change: on_change.map(|handler| {
            ListenerCallback::new(move |event: Event<TextChangeEvent>| {
                handler.call((*event.data()).clone())
            })
            .erase()
        }),
        on_submit: on_submit.map(|handler| {
            ListenerCallback::new(move |event: Event<String>| handler.call((*event.data()).clone()))
                .erase()
        }),
        on_key: on_key.map(|handler| {
            ListenerCallback::new(move |event: Event<TuiKeyEvent>| handler.call(*event.data()))
                .erase()
        }),
        ..NodeListeners::default()
    }
    .into())
}

#[component]
pub fn VirtualList(
    total: usize,
    viewport_rows: usize,
    scroll_offset: usize,
    #[props(default = 2)] overscan: usize,
    render_item: Callback<usize, Element>,
    #[props(default)] id: Option<String>,
    #[props(default = 1.0)] flex_grow: f32,
    #[props(default)] on_wheel: Option<EventHandler<ScrollWheelEvent>>,
) -> Element {
    let start = scroll_offset.saturating_sub(overscan).min(total);
    let end = scroll_offset
        .saturating_add(viewport_rows)
        .saturating_add(overscan)
        .min(total);
    let items: Vec<Element> = (start..end).map(|index| render_item.call(index)).collect();
    rsx! {
        ScrollView {
            id,
            flex_grow,
            scroll_y: 0,
            scrollbar: total > viewport_rows,
            on_wheel,
            for item in items {
                {item}
            }
        }
    }
}

#[component]
pub fn Modal(
    #[props(default)] id: Option<String>,
    #[props(default = true)] backdrop: bool,
    #[props(default = Val::Percent(60.0))] width: Val,
    #[props(default = Val::Auto)] height: Val,
    #[props(default = BorderStyle::Rounded)] border: BorderStyle,
    #[props(default)] border_color: Color,
    #[props(default)] bg: Color,
    #[props(default)] fg: Color,
    #[props(default = 100)] z_index: i32,
    #[props(default)] on_key: Option<EventHandler<TuiKeyEvent>>,
    #[props(default)] children: Element,
) -> Element {
    let style = TuiStyle {
        position: PositionType::Absolute,
        left: Val::Percent(20.0),
        top: Val::Percent(15.0),
        width,
        height,
        border,
        border_color,
        padding: EdgeInsets::from((1, 0)),
        cell: CellStyle {
            fg,
            bg,
            ..CellStyle::default()
        },
        z_index,
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::Modal { backdrop },
            id,
            focusable: true,
            style,
        },
        on_key: on_key.map(|handler| {
            ListenerCallback::new(move |event: Event<TuiKeyEvent>| handler.call(*event.data()))
                .erase()
        }),
        children: Some(children),
        ..NodeListeners::default()
    }
    .into())
}

#[component]
pub fn Popover(
    #[props(default)] id: Option<String>,
    left: Val,
    top: Val,
    width: Val,
    #[props(default)] height: Val,
    #[props(default = BorderStyle::Rounded)] border: BorderStyle,
    #[props(default)] border_color: Color,
    #[props(default)] bg: Color,
    #[props(default)] fg: Color,
    #[props(default = 80)] z_index: i32,
    #[props(default)] children: Element,
) -> Element {
    let style = TuiStyle {
        position: PositionType::Absolute,
        left,
        top,
        width,
        height,
        border,
        border_color,
        cell: CellStyle {
            fg,
            bg,
            ..CellStyle::default()
        },
        z_index,
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::Box,
            id,
            focusable: false,
            style,
        },
        children: Some(children),
        ..NodeListeners::default()
    }
    .into())
}

#[component]
pub fn Rule(
    #[props(default)] vertical: bool,
    #[props(default)] fg: Color,
    #[props(default)] bg: Color,
    #[props(default)] on_mouse: Option<EventHandler<TuiMouseEvent>>,
) -> Element {
    let (width, height) = if vertical {
        (Val::Px(1.0), Val::Percent(100.0))
    } else {
        (Val::Percent(100.0), Val::Px(1.0))
    };
    let style = TuiStyle {
        width,
        height,
        flex_shrink: 0.0,
        cell: CellStyle {
            fg,
            bg,
            ..CellStyle::default()
        },
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::Rule { vertical },
            id: None,
            focusable: false,
            style,
        },
        on_mouse: on_mouse.map(|handler| {
            ListenerCallback::new(move |event: Event<TuiMouseEvent>| handler.call(*event.data()))
                .erase()
        }),
        ..NodeListeners::default()
    }
    .into())
}

#[component]
pub fn Badge(
    label: String,
    #[props(default)] fg: Color,
    #[props(default)] bg: Color,
    #[props(default = true)] bold: bool,
) -> Element {
    rsx! {
        Text {
            text: format!(" {label} "),
            fg,
            bg,
            bold,
        }
    }
}

#[component]
pub fn KeyHint(
    shortcut: String,
    label: String,
    #[props(default)] key_fg: Color,
    #[props(default)] label_fg: Color,
) -> Element {
    rsx! {
        View {
            direction: Direction::Row,
            column_gap: 1,
            Text { text: format!("[{shortcut}]"), fg: key_fg, bold: true }
            Text { text: label, fg: label_fg, dim: true }
        }
    }
}

#[component]
pub fn MatrixRain(
    #[props(default)] tick: u64,
    #[props(default = Val::Percent(100.0))] width: Val,
    #[props(default)] height: Val,
    #[props(default = Color::Rgb(110, 190, 140))] fg: Color,
    #[props(default)] bg: Color,
) -> Element {
    let style = TuiStyle {
        width,
        height,
        flex_grow: 1.0,
        cell: CellStyle {
            fg,
            bg,
            ..CellStyle::default()
        },
        ..TuiStyle::default()
    };
    Ok(NodeListeners {
        spec: NodeSpec {
            kind: NodeKind::MatrixRain { tick },
            id: None,
            focusable: false,
            style,
        },
        ..NodeListeners::default()
    }
    .into())
}
