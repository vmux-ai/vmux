use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

pub use crate::components::toast::{ToastItem, ToastStack, ToastTone};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastPosition {
    TopRight,
    TopCenter,
    #[default]
    BottomRight,
    BottomCenter,
    BottomLeft,
}

impl ToastPosition {
    pub const fn container_class(self) -> &'static str {
        match self {
            Self::TopRight => "top-4 right-4 items-end",
            Self::TopCenter => "top-4 left-1/2 -translate-x-1/2 items-center",
            Self::BottomRight => "right-4 bottom-4 items-end",
            Self::BottomCenter => "bottom-4 left-1/2 -translate-x-1/2 items-center",
            Self::BottomLeft => "bottom-4 left-4 items-start",
        }
    }

    pub const fn attr(self) -> &'static str {
        match self {
            Self::TopRight => "top-right",
            Self::TopCenter => "top-center",
            Self::BottomRight => "bottom-right",
            Self::BottomCenter => "bottom-center",
            Self::BottomLeft => "bottom-left",
        }
    }
}

#[component]
pub fn ToastHost(
    items: Vec<ToastItem>,
    on_dismiss: EventHandler<String>,
    #[props(default)] on_action: Option<EventHandler<String>>,
    #[props(default)] position: ToastPosition,
    #[props(default = 5)] max_visible: usize,
    #[props(default)] class: String,
) -> Element {
    if items.is_empty() {
        return rsx! {};
    }
    let limit = max_visible.max(1);
    let hidden_count = items.len().saturating_sub(limit);
    let visible: Vec<ToastItem> = items.iter().skip(hidden_count).cloned().collect();
    let escape_dismiss_id = visible.last().map(|item| item.id.clone());

    rsx! {
        div {
            role: "region",
            aria_label: translate("toast-stack-label"),
            "data-vmux-toast-host": "",
            "data-vmux-toast-position": position.attr(),
            "data-vmux-toast-overflow": (hidden_count > 0).then(|| hidden_count.to_string()),
            class: cn([
                "pointer-events-none fixed z-[1100] flex w-full max-w-sm flex-col gap-2",
                position.container_class(),
                class.as_str(),
            ]),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape
                    && let Some(id) = escape_dismiss_id.as_ref()
                {
                    event.prevent_default();
                    on_dismiss.call(id.clone());
                }
            },
            for item in visible {
                ToastHostCard {
                    key: "toast-host-{item.id}",
                    item,
                    on_dismiss,
                    on_action,
                }
            }
        }
    }
}

#[component]
fn ToastHostCard(
    item: ToastItem,
    on_dismiss: EventHandler<String>,
    on_action: Option<EventHandler<String>>,
) -> Element {
    let dismiss_id = item.id.clone();
    let escape_id = item.id.clone();
    let action_id = item.id.clone();
    let is_error = item.tone == ToastTone::Error;
    let role = if is_error { "alert" } else { "status" };
    let aria_live = if is_error { "assertive" } else { "polite" };
    let (icon, badge_class, tone_name) = match item.tone {
        ToastTone::Info => (
            LineIcon::AlertCircle,
            "bg-primary-subtle text-primary",
            "info",
        ),
        ToastTone::Success => (LineIcon::Check, "bg-success-subtle text-success", "success"),
        ToastTone::Warning => (
            LineIcon::AlertCircle,
            "bg-warning-subtle text-warning",
            "warning",
        ),
        ToastTone::Error => (
            LineIcon::AlertCircle,
            "bg-destructive-subtle text-destructive",
            "error",
        ),
    };
    let dismiss_label = translate("toast-dismiss");

    rsx! {
        div {
            role,
            aria_live,
            aria_atomic: "true",
            tabindex: "0",
            "data-vmux-toast-id": "{item.id}",
            "data-vmux-toast-tone": tone_name,
            class: "pointer-events-auto flex w-full items-start gap-2.5 rounded-xl bg-popover p-3 text-ui-xs text-foreground shadow-[var(--shadow-popover)] ring-1 ring-border focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 animate-[vmux-popup-in_180ms_cubic-bezier(0.22,1,0.36,1)] motion-reduce:animate-none",
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape {
                    event.prevent_default();
                    event.stop_propagation();
                    on_dismiss.call(escape_id.clone());
                }
            },
            span {
                aria_hidden: "true",
                class: cn([
                    "mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-full",
                    badge_class,
                ]),
                LineIconView {
                    icon,
                    class: "size-3".to_string(),
                }
            }
            div { class: "min-w-0 flex-1 space-y-0.5",
                p { class: "font-medium text-foreground", "{item.title}" }
                if let Some(detail) = &item.detail {
                    p { class: "text-muted-foreground", "{detail}" }
                }
            }
            if let (Some(label), Some(handler)) = (&item.action_label, on_action) {
                button {
                    r#type: "button",
                    "data-vmux-toast-action": "{item.id}",
                    class: "shrink-0 cursor-pointer rounded-md bg-surface-hover px-2 py-1 text-[11px] font-medium text-foreground transition-colors hover:bg-surface-active focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                    onclick: move |_| handler.call(action_id.clone()),
                    "{label}"
                }
            }
            button {
                r#type: "button",
                aria_label: "{dismiss_label}",
                title: "{dismiss_label}",
                "data-vmux-toast-dismiss": "{item.id}",
                class: "flex size-5 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                onclick: move |_| on_dismiss.call(dismiss_id.clone()),
                LineIconView {
                    icon: LineIcon::X,
                    class: "size-3".to_string(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    fn sample_toasts() -> Vec<ToastItem> {
        vec![
            ToastItem {
                id: "t-info".into(),
                title: "Sync complete".into(),
                detail: Some("3 tasks updated".into()),
                tone: ToastTone::Info,
                action_label: Some("Undo".into()),
            },
            ToastItem {
                id: "t-err".into(),
                title: "Save failed".into(),
                detail: Some("Permission denied".into()),
                tone: ToastTone::Error,
                action_label: None,
            },
        ]
    }

    #[component]
    fn EmptyToastFixture() -> Element {
        rsx! {
            ToastHost {
                items: Vec::new(),
                on_dismiss: move |_| {},
            }
        }
    }

    #[component]
    fn ToastHostFixture(
        items: Vec<ToastItem>,
        max_visible: usize,
        position: ToastPosition,
    ) -> Element {
        rsx! {
            ToastHost {
                items,
                max_visible,
                position,
                on_dismiss: move |_| {},
                on_action: move |_| {},
            }
        }
    }

    #[component]
    fn InteractiveToastFixture() -> Element {
        let mut last_action = use_signal(String::new);
        let mut last_dismiss = use_signal(String::new);
        rsx! {
            ToastHost {
                items: sample_toasts(),
                on_dismiss: move |id| last_dismiss.set(id),
                on_action: move |id| last_action.set(id),
            }
            div { "acted={last_action} dismissed={last_dismiss}" }
        }
    }

    #[test]
    fn toast_host_renders_empty_when_no_items() {
        let mut dom = VirtualDom::new(EmptyToastFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(!html.contains("data-vmux-toast-host"), "{html}");
    }

    #[test]
    fn toast_host_renders_aria_live_regions_actions_and_dismiss_controls() {
        let mut dom = VirtualDom::new_with_props(
            ToastHostFixture,
            ToastHostFixtureProps {
                items: sample_toasts(),
                max_visible: 5,
                position: ToastPosition::TopRight,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-toast-host"), "{html}");
        assert!(
            html.contains("data-vmux-toast-position=\"top-right\""),
            "{html}"
        );
        assert!(html.contains("role=\"status\""), "{html}");
        assert!(html.contains("aria-live=\"polite\""), "{html}");
        assert!(html.contains("role=\"alert\""), "{html}");
        assert!(html.contains("aria-live=\"assertive\""), "{html}");
        assert!(html.contains("Sync complete"), "{html}");
        assert!(html.contains("3 tasks updated"), "{html}");
        assert!(html.contains("data-vmux-toast-action=\"t-info\""), "{html}");
        assert!(html.contains("Undo"), "{html}");
        assert!(html.contains("data-vmux-toast-dismiss=\"t-err\""), "{html}");
    }

    #[test]
    fn toast_host_caps_visible_stack_and_tracks_overflow() {
        let items: Vec<ToastItem> = (0..7)
            .map(|idx| ToastItem {
                id: format!("toast-{idx}"),
                title: format!("Toast {idx}"),
                detail: None,
                tone: ToastTone::Success,
                action_label: None,
            })
            .collect();
        let mut dom = VirtualDom::new_with_props(
            ToastHostFixture,
            ToastHostFixtureProps {
                items,
                max_visible: 3,
                position: ToastPosition::BottomRight,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert_eq!(html.matches("data-vmux-toast-id=\"").count(), 3);
        assert!(html.contains("data-vmux-toast-overflow=\"4\""), "{html}");
        assert!(!html.contains("data-vmux-toast-id=\"toast-0\""), "{html}");
        assert!(html.contains("data-vmux-toast-id=\"toast-6\""), "{html}");
    }

    #[test]
    fn toast_host_action_and_dismiss_callbacks_fire_with_item_ids() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(InteractiveToastFixture);
        let rendered = dom.rebuild_to_vec();
        let find_button = |attr_name: &str, expected: &str| {
            rendered.edits.iter().find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name,
                    value: AttributeValue::Text(text),
                    id,
                    ..
                } if *name == attr_name && text == expected => Some(*id),
                _ => None,
            })
        };
        let action_btn =
            find_button("data-vmux-toast-action", "t-info").expect("toast action button");
        let dismiss_btn =
            find_button("data-vmux-toast-dismiss", "t-err").expect("toast dismiss button");
        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        dom.runtime().handle_event("click", click(), action_btn);
        dom.runtime().handle_event("click", click(), dismiss_btn);
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("acted=t-info dismissed=t-err"), "{html}");
    }
}
