use dioxus::prelude::*;

use crate::cn::cn;
use crate::surface::{
    Axis, SemanticTone, SurfaceAlign, SurfaceBorder, SurfaceInsets, SurfaceJustify, SurfaceKeyCode,
    SurfaceKeyEvent, SurfaceRole, SurfaceSize, SurfaceStyle, SurfaceTextChange, SurfaceWheelEvent,
};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SurfaceElement, SurfaceKind, SurfaceListener, SurfaceListeners, SurfaceNodeSpec,
    SurfaceOverflow, use_renderer,
};

use super::html_classes::{BorderClass, RoleSurfaceClass, ViewClasses};

#[component]
pub fn Pressable(
    #[props(default)] id: Option<String>,
    #[props(default = Axis::Horizontal)] axis: Axis,
    #[props(default)] width: SurfaceSize,
    #[props(default)] flex_grow: f32,
    #[props(default)] padding: SurfaceInsets,
    #[props(default)] gap: u16,
    #[props(default = SurfaceAlign::Center)] align: SurfaceAlign,
    #[props(default)] justify: SurfaceJustify,
    #[props(default)] border: SurfaceBorder,
    #[props(default)] role: SurfaceRole,
    #[props(default)] tone: SemanticTone,
    #[props(default)] disabled: bool,
    #[props(default)] active: bool,
    #[props(default)] html_role: Option<String>,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] aria_selected: Option<bool>,
    #[props(default)] class: String,
    #[props(default)] on_press: Option<EventHandler<()>>,
    #[props(default)] on_key: Option<EventHandler<SurfaceKeyEvent>>,
    #[props(default)] on_focus: Option<EventHandler<()>>,
    #[props(default)] children: Element,
) -> Element {
    let style = SurfaceStyle {
        axis,
        width,
        flex_grow,
        flex_shrink: if flex_grow > 0.0 { 1.0 } else { 0.0 },
        padding,
        gap,
        align,
        justify,
        border,
        role,
        tone,
        bold: active,
        dim: disabled,
        ..SurfaceStyle::default()
    };
    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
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
        return Ok(VNode::from(SurfaceElement {
            spec: SurfaceNodeSpec {
                kind: SurfaceKind::Button { disabled, active },
                id,
                focusable: !disabled,
                style,
            },
            listeners,
            children: Some(children),
        }));
    }
    let view_classes = String::from(ViewClasses(&style));
    let classes = cn([
        view_classes.as_str(),
        if disabled {
            "opacity-50 pointer-events-none"
        } else {
            "cursor-pointer"
        },
        class.as_str(),
    ]);
    let resolved_role = html_role.unwrap_or_else(|| "button".to_string());
    let tab_index = (!disabled).then_some("0");
    rsx! {
        div {
            id,
            role: "{resolved_role}",
            tabindex: tab_index,
            aria_label,
            aria_disabled: disabled.then_some("true"),
            aria_selected,
            "data-active": active.then_some("true"),
            class: "{classes}",
            onfocus: move |_| {
                if !disabled
                    && let Some(handler) = &on_focus
                {
                    handler.call(());
                }
            },
            onclick: move |event: MouseEvent| {
                if !disabled
                    && let Some(handler) = &on_press
                {
                    event.stop_propagation();
                    handler.call(());
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if disabled {
                    return;
                }
                let key = SurfaceKeyEvent::from(event.data().as_ref());
                if matches!(key.code, SurfaceKeyCode::Enter | SurfaceKeyCode::Char(' '))
                    && let Some(handler) = &on_press
                {
                    handler.call(());
                    return;
                }
                if let Some(handler) = &on_key {
                    handler.call(key);
                }
            },
            {children}
        }
    }
}

#[component]
pub fn TextInput(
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
    #[props(default)] flex_grow: f32,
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
            flex_grow,
            flex_shrink: if flex_grow > 0.0 { 1.0 } else { 0.0 },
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
        } else if flex_grow > 0.0 {
            "min-w-0 flex-1"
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
pub fn ScrollView(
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
