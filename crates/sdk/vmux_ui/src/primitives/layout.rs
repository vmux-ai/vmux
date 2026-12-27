use dioxus::prelude::*;

use crate::cn::cn;
use crate::surface::{
    Axis, SemanticTone, SurfaceAlign, SurfaceBorder, SurfaceInsets, SurfaceJustify,
    SurfaceKeyEvent, SurfacePointerButton, SurfacePointerEvent, SurfacePointerKind, SurfaceRole,
    SurfaceSize, SurfaceStyle, SurfaceWrap,
};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SurfaceElement, SurfaceKind, SurfaceListener, SurfaceListeners, SurfaceNodeSpec,
    use_renderer,
};

use super::html_classes::{BadgeToneClass, StackClasses, TextToneClass, WrapClass};

#[component]
pub fn Stack(
    #[props(default)] id: Option<String>,
    #[props(default)] axis: Axis,
    #[props(default)] width: SurfaceSize,
    #[props(default)] height: SurfaceSize,
    #[props(default)] flex_grow: f32,
    #[props(default)] padding: SurfaceInsets,
    #[props(default)] gap: u16,
    #[props(default)] align: SurfaceAlign,
    #[props(default)] justify: SurfaceJustify,
    #[props(default)] border: SurfaceBorder,
    #[props(default)] role: SurfaceRole,
    #[props(default)] tone: SemanticTone,
    #[props(default)] focusable: bool,
    #[props(default)] class: String,
    #[props(default)] on_key: Option<EventHandler<SurfaceKeyEvent>>,
    #[props(default)] on_pointer: Option<EventHandler<SurfacePointerEvent>>,
    #[props(default)] children: Element,
) -> Element {
    let style = SurfaceStyle {
        axis,
        width,
        height,
        flex_grow,
        padding,
        gap,
        align,
        justify,
        border,
        role,
        tone,
        ..SurfaceStyle::default()
    };
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let listeners = SurfaceListeners {
            on_key: on_key.map(|handler| SurfaceListener::from(handler).0),
            on_pointer: on_pointer.map(|handler| SurfaceListener::from(handler).0),
            ..SurfaceListeners::default()
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Box,
                id,
                focusable,
                style,
            },
            listeners,
            children: Some(children),
        }));
    }
    let classes = cn([&String::from(StackClasses(&style)), &class]);
    let tab_index = focusable.then_some("0");
    rsx! {
        div {
            id,
            class: "{classes}",
            tabindex: tab_index,
            onkeydown: move |event: KeyboardEvent| {
                if let Some(handler) = &on_key {
                    handler.call(SurfaceKeyEvent::from(event.data().as_ref()));
                }
            },
            onmousedown: move |event: MouseEvent| {
                if let Some(handler) = &on_pointer {
                    let button = SurfacePointerButton::from(event.trigger_button());
                    handler.call(SurfacePointerEvent::from((
                        event.data().as_ref(),
                        SurfacePointerKind::Down(button),
                    )));
                }
            },
            {children}
        }
    }
}

#[component]
pub fn Row(
    #[props(default)] id: Option<String>,
    #[props(default)] width: SurfaceSize,
    #[props(default)] height: SurfaceSize,
    #[props(default)] flex_grow: f32,
    #[props(default)] padding: SurfaceInsets,
    #[props(default)] gap: u16,
    #[props(default = SurfaceAlign::Center)] align: SurfaceAlign,
    #[props(default)] justify: SurfaceJustify,
    #[props(default)] border: SurfaceBorder,
    #[props(default)] role: SurfaceRole,
    #[props(default)] tone: SemanticTone,
    #[props(default)] focusable: bool,
    #[props(default)] class: String,
    #[props(default)] on_key: Option<EventHandler<SurfaceKeyEvent>>,
    #[props(default)] on_pointer: Option<EventHandler<SurfacePointerEvent>>,
    #[props(default)] children: Element,
) -> Element {
    rsx! {
        Stack {
            id,
            axis: Axis::Horizontal,
            width,
            height,
            flex_grow,
            padding,
            gap,
            align,
            justify,
            border,
            role,
            tone,
            focusable,
            class,
            on_key,
            on_pointer,
            {children}
        }
    }
}

#[component]
pub fn Column(
    #[props(default)] id: Option<String>,
    #[props(default)] width: SurfaceSize,
    #[props(default)] height: SurfaceSize,
    #[props(default)] flex_grow: f32,
    #[props(default)] padding: SurfaceInsets,
    #[props(default)] gap: u16,
    #[props(default)] align: SurfaceAlign,
    #[props(default)] justify: SurfaceJustify,
    #[props(default)] border: SurfaceBorder,
    #[props(default)] role: SurfaceRole,
    #[props(default)] tone: SemanticTone,
    #[props(default)] focusable: bool,
    #[props(default)] class: String,
    #[props(default)] on_key: Option<EventHandler<SurfaceKeyEvent>>,
    #[props(default)] on_pointer: Option<EventHandler<SurfacePointerEvent>>,
    #[props(default)] children: Element,
) -> Element {
    rsx! {
        Stack {
            id,
            axis: Axis::Vertical,
            width,
            height,
            flex_grow,
            padding,
            gap,
            align,
            justify,
            border,
            role,
            tone,
            focusable,
            class,
            on_key,
            on_pointer,
            {children}
        }
    }
}

#[component]
pub fn SurfaceText(
    text: String,
    #[props(default)] id: Option<String>,
    #[props(default)] tone: SemanticTone,
    #[props(default)] bold: bool,
    #[props(default)] dim: bool,
    #[props(default)] italic: bool,
    #[props(default)] underline: bool,
    #[props(default)] strikethrough: bool,
    #[props(default)] wrap: SurfaceWrap,
    #[props(default)] class: String,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let style = SurfaceStyle {
            flex_shrink: 0.0,
            tone,
            bold,
            dim,
            italic,
            underline,
            strikethrough,
            wrap,
            ..SurfaceStyle::default()
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Text(text),
                id,
                focusable: false,
                style,
            },
            listeners: SurfaceListeners::default(),
            children: None,
        }));
    }
    let tone_class: &'static str = TextToneClass(tone).into();
    let wrap_class: &'static str = WrapClass(wrap).into();
    let classes = cn([
        tone_class,
        wrap_class,
        if bold { "font-semibold" } else { "" },
        if dim { "opacity-60" } else { "" },
        if italic { "italic" } else { "" },
        if underline { "underline" } else { "" },
        if strikethrough { "line-through" } else { "" },
        &class,
    ]);
    rsx! {
        span {
            id,
            class: "{classes}",
            "{text}"
        }
    }
}

#[component]
pub fn SurfaceBadge(
    label: String,
    #[props(default)] id: Option<String>,
    #[props(default)] tone: SemanticTone,
    #[props(default = true)] bold: bool,
    #[props(default)] class: String,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let style = SurfaceStyle {
            flex_shrink: 0.0,
            role: SurfaceRole::Badge,
            tone,
            bold,
            ..SurfaceStyle::default()
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Text(format!(" {label} ")),
                id,
                focusable: false,
                style,
            },
            listeners: SurfaceListeners::default(),
            children: None,
        }));
    }
    let tone_class: &'static str = BadgeToneClass(tone).into();
    let classes = cn([
        "inline-flex items-center rounded-full px-2 py-0.5 text-ui-xs",
        tone_class,
        if bold { "font-semibold" } else { "" },
        &class,
    ]);
    rsx! {
        span {
            id,
            class: "{classes}",
            "{label}"
        }
    }
}

#[component]
pub fn SurfaceDivider(
    #[props(default)] id: Option<String>,
    #[props(default)] vertical: bool,
    #[props(default = SemanticTone::Muted)] tone: SemanticTone,
    #[props(default)] class: String,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let (width, height) = if vertical {
            (SurfaceSize::Cells(1), SurfaceSize::Fill)
        } else {
            (SurfaceSize::Fill, SurfaceSize::Cells(1))
        };
        let style = SurfaceStyle {
            width,
            height,
            flex_shrink: 0.0,
            role: SurfaceRole::Divider,
            tone,
            ..SurfaceStyle::default()
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Divider { vertical },
                id,
                focusable: false,
                style,
            },
            listeners: SurfaceListeners::default(),
            children: None,
        }));
    }
    let _ = tone;
    let orientation = if vertical { "vertical" } else { "horizontal" };
    let size_class = if vertical {
        "w-px self-stretch"
    } else {
        "h-px w-full"
    };
    let classes = cn(["bg-border shrink-0", size_class, &class]);
    rsx! {
        div {
            id,
            role: "separator",
            aria_orientation: orientation,
            class: "{classes}",
        }
    }
}

#[component]
pub fn KeyHint(
    shortcut: String,
    label: String,
    #[props(default)] id: Option<String>,
    #[props(default)] class: String,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return rsx! {
            Row {
                id,
                gap: 1,
                SurfaceText {
                    text: format!("[{shortcut}]"),
                    tone: SemanticTone::Primary,
                    bold: true,
                }
                SurfaceText {
                    text: label,
                    tone: SemanticTone::Muted,
                    dim: true,
                }
            }
        };
    }
    let classes = cn(["inline-flex items-center gap-1.5 text-ui-xs", &class]);
    rsx! {
        span {
            id,
            class: "{classes}",
            kbd {
                class: "rounded border border-border bg-muted px-1.5 py-0.5 font-mono text-ui-xxs font-semibold text-foreground",
                "{shortcut}"
            }
            span {
                class: "text-muted-foreground",
                "{label}"
            }
        }
    }
}
