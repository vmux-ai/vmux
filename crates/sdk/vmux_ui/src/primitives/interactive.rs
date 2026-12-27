use dioxus::prelude::*;

use crate::cn::cn;
#[cfg(feature = "tui")]
use crate::surface::{
    Axis, Renderer, SurfaceElement, SurfaceInsets, SurfaceKind, SurfaceListener, SurfaceListeners,
    SurfaceNodeSpec, SurfaceOverflow, SurfaceStyle, use_renderer,
};
use crate::surface::{
    SemanticTone, SurfaceBorder, SurfaceKeyCode, SurfaceKeyEvent, SurfaceRole, SurfaceSize,
    SurfaceTextChange, SurfaceWheelEvent,
};

use super::html_classes::{BorderClass, ButtonToneClass, RoleSurfaceClass};
#[cfg(feature = "tui")]
use super::layout::SurfaceText;

#[component]
pub fn ActionButton(
    label: String,
    #[props(default)] id: Option<String>,
    #[props(default)] tone: SemanticTone,
    #[props(default)] disabled: bool,
    #[props(default)] active: bool,
    #[props(default)] border: SurfaceBorder,
    #[props(default)] class: String,
    #[props(default)] on_press: Option<EventHandler<()>>,
    #[props(default)] on_key: Option<EventHandler<SurfaceKeyEvent>>,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let style = SurfaceStyle {
            axis: Axis::Horizontal,
            flex_shrink: 0.0,
            padding: SurfaceInsets::from((1, 0)),
            border,
            role: SurfaceRole::Button,
            tone,
            bold: active,
            dim: disabled,
            ..SurfaceStyle::default()
        };
        let listeners = SurfaceListeners {
            on_press: (!disabled)
                .then_some(on_press)
                .flatten()
                .map(|handler| SurfaceListener::from(handler).0),
            on_key: (!disabled)
                .then_some(on_key)
                .flatten()
                .map(|handler| SurfaceListener::from(handler).0),
            ..SurfaceListeners::default()
        };
        let child = rsx! {
            SurfaceText {
                text: label,
                tone,
                bold: active,
                dim: disabled,
            }
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Button { disabled, active },
                id,
                focusable: !disabled,
                style,
            },
            listeners,
            children: Some(child),
        }));
    }
    let tone_class: &'static str = ButtonToneClass(tone).into();
    let border_class: &'static str = BorderClass(border).into();
    let classes = cn([
        "inline-flex items-center justify-center rounded-md px-3 py-1.5 text-ui-sm font-medium transition-colors",
        tone_class,
        border_class,
        if active { "ring-2 ring-ring" } else { "" },
        if disabled {
            "opacity-50 pointer-events-none"
        } else {
            "cursor-pointer"
        },
        &class,
    ]);
    rsx! {
        button {
            r#type: "button",
            id,
            disabled,
            "data-active": active.then_some("true"),
            class: "{classes}",
            onclick: move |_| {
                if !disabled
                    && let Some(handler) = &on_press
                {
                    handler.call(());
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if disabled {
                    return;
                }
                if let Some(handler) = &on_key {
                    handler.call(SurfaceKeyEvent::from(event.data().as_ref()));
                }
            },
            "{label}"
        }
    }
}

#[component]
pub fn TextField(
    value: String,
    #[props(default)] id: Option<String>,
    #[props(default)] placeholder: String,
    #[props(default)] caret: Option<usize>,
    #[props(default)] multiline: bool,
    #[props(default)] focused: bool,
    #[props(default)] disabled: bool,
    #[props(default)] border: SurfaceBorder,
    #[props(default)] width: SurfaceSize,
    #[props(default)] height: SurfaceSize,
    #[props(default)] class: String,
    #[props(default)] on_change: Option<EventHandler<SurfaceTextChange>>,
    #[props(default)] on_submit: Option<EventHandler<String>>,
    #[props(default)] on_key: Option<EventHandler<SurfaceKeyEvent>>,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let resolved_caret = caret.unwrap_or(value.len()).min(value.len());
        let resolved_height = if matches!(height, SurfaceSize::Auto) {
            SurfaceSize::Cells(1)
        } else {
            height
        };
        let style = SurfaceStyle {
            width,
            height: resolved_height,
            flex_shrink: 0.0,
            border,
            role: SurfaceRole::Input,
            dim: disabled,
            ..SurfaceStyle::default()
        };
        let listeners = SurfaceListeners {
            on_change: (!disabled)
                .then_some(on_change)
                .flatten()
                .map(|handler| SurfaceListener::from(handler).0),
            on_submit: (!disabled)
                .then_some(on_submit)
                .flatten()
                .map(|handler| SurfaceListener::from(handler).0),
            on_key: (!disabled)
                .then_some(on_key)
                .flatten()
                .map(|handler| SurfaceListener::from(handler).0),
            ..SurfaceListeners::default()
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Input {
                    value,
                    placeholder,
                    caret: resolved_caret,
                    multiline,
                    focused,
                    disabled,
                },
                id,
                focusable: !disabled,
                style,
            },
            listeners,
            children: None,
        }));
    }
    let _ = (caret, height);
    let border_class: &'static str = BorderClass(border).into();
    let classes = cn([
        "rounded-md border border-input bg-background px-2.5 py-1.5 text-ui-sm text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-2 focus:ring-ring",
        if matches!(width, SurfaceSize::Fill) {
            "w-full"
        } else {
            ""
        },
        border_class,
        if disabled { "opacity-50" } else { "" },
        &class,
    ]);
    let submit_value = value.clone();
    if multiline {
        return rsx! {
            textarea {
                id,
                value: "{value}",
                placeholder: "{placeholder}",
                disabled,
                "data-focused": focused.then_some("true"),
                class: "{classes}",
                oninput: move |event: FormEvent| {
                    if !disabled
                        && let Some(handler) = &on_change
                    {
                        let next = event.value();
                        let next_caret = next.len();
                        handler.call(SurfaceTextChange {
                            value: next,
                            caret: next_caret,
                        });
                    }
                },
                onkeydown: move |event: KeyboardEvent| {
                    if disabled {
                        return;
                    }
                    let key_event = SurfaceKeyEvent::from(event.data().as_ref());
                    if key_event.code == SurfaceKeyCode::Enter
                        && (key_event.modifiers.ctrl || key_event.modifiers.super_key)
                        && let Some(handler) = &on_submit
                    {
                        handler.call(submit_value.clone());
                        return;
                    }
                    if let Some(handler) = &on_key {
                        handler.call(key_event);
                    }
                },
            }
        };
    }
    rsx! {
        input {
            r#type: "text",
            id,
            value: "{value}",
            placeholder: "{placeholder}",
            disabled,
            "data-focused": focused.then_some("true"),
            class: "{classes}",
            oninput: move |event: FormEvent| {
                if !disabled
                    && let Some(handler) = &on_change
                {
                    let next = event.value();
                    let next_caret = next.len();
                    handler.call(SurfaceTextChange {
                        value: next,
                        caret: next_caret,
                    });
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if disabled {
                    return;
                }
                let key_event = SurfaceKeyEvent::from(event.data().as_ref());
                if key_event.code == SurfaceKeyCode::Enter
                    && let Some(handler) = &on_submit
                {
                    handler.call(submit_value.clone());
                    return;
                }
                if let Some(handler) = &on_key {
                    handler.call(key_event);
                }
            },
        }
    }
}

#[component]
pub fn ScrollBox(
    #[props(default)] id: Option<String>,
    #[props(default)] width: SurfaceSize,
    #[props(default)] height: SurfaceSize,
    #[props(default = 1.0)] flex_grow: f32,
    #[props(default)] scroll_x: u16,
    #[props(default)] scroll_y: u16,
    #[props(default = true)] scrollbar: bool,
    #[props(default)] border: SurfaceBorder,
    #[props(default)] role: SurfaceRole,
    #[props(default)] class: String,
    #[props(default)] on_wheel: Option<EventHandler<SurfaceWheelEvent>>,
    #[props(default)] children: Element,
) -> Element {
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        let style = SurfaceStyle {
            axis: Axis::Vertical,
            width,
            height,
            flex_grow,
            border,
            role,
            overflow: SurfaceOverflow::Scroll,
            ..SurfaceStyle::default()
        };
        let listeners = SurfaceListeners {
            on_wheel: on_wheel.map(|handler| SurfaceListener::from(handler).0),
            ..SurfaceListeners::default()
        };
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Scroll {
                    scroll_x,
                    scroll_y,
                    scrollbar,
                },
                id,
                focusable: false,
                style,
            },
            listeners,
            children: Some(children),
        }));
    }
    let _ = (scroll_x, scroll_y, scrollbar);
    let role_class: &'static str = RoleSurfaceClass(role).into();
    let border_class: &'static str = BorderClass(border).into();
    let classes = cn([
        "flex flex-col overflow-auto",
        if matches!(width, SurfaceSize::Fill) {
            "w-full"
        } else {
            ""
        },
        if matches!(height, SurfaceSize::Fill) {
            "h-full"
        } else {
            ""
        },
        if flex_grow > 0.0 { "flex-1" } else { "" },
        role_class,
        border_class,
        &class,
    ]);
    rsx! {
        div {
            id,
            class: "{classes}",
            onwheel: move |event: WheelEvent| {
                if let Some(handler) = &on_wheel {
                    handler.call(SurfaceWheelEvent::from(event.data().as_ref()));
                }
            },
            {children}
        }
    }
}
