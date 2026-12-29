use crate::cn::cn;
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastTone {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastItem {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub tone: ToastTone,
    pub action_label: Option<String>,
}

#[component]
pub fn ToastStack(
    items: Vec<ToastItem>,
    on_dismiss: EventHandler<String>,
    #[props(default)] on_action: Option<EventHandler<String>>,
    #[props(default)] class: String,
) -> Element {
    if items.is_empty() {
        return rsx! {};
    }
    rsx! {
        div {
            role: "region",
            aria_live: "polite",
            aria_label: translate("toast-stack-label"),
            "data-vmux-toast-stack": "",
            class: cn(["flex w-full max-w-sm flex-col gap-2", class.as_str()]),
            for item in items {
                {
                    let dismiss_id = item.id.clone();
                    let action_id = item.id.clone();
                    let item_role = if item.tone == ToastTone::Error {
                        "alert"
                    } else {
                        "status"
                    };
                    let accent_class = match item.tone {
                        ToastTone::Info => "bg-primary",
                        ToastTone::Success => "bg-success",
                        ToastTone::Warning => "bg-warning",
                        ToastTone::Error => "bg-destructive",
                    };
                    rsx! {
                        div {
                            key: "toast-{item.id}",
                            role: item_role,
                            class: "flex items-start gap-2.5 rounded-xl bg-popover p-3 text-ui-xs text-foreground shadow-[var(--shadow-popover)] ring-1 ring-border animate-[vmux-popup-in_180ms_cubic-bezier(0.22,1,0.36,1)] motion-reduce:animate-none",
                            span { class: cn(["mt-1 size-2 shrink-0 rounded-full", accent_class]) }
                            div { class: "min-w-0 flex-1 space-y-0.5",
                                p { class: "font-medium text-foreground", "{item.title}" }
                                if let Some(detail) = &item.detail {
                                    p { class: "text-muted-foreground", "{detail}" }
                                }
                            }
                            if let (Some(label), Some(handler)) = (&item.action_label, on_action) {
                                button {
                                    r#type: "button",
                                    class: "shrink-0 cursor-pointer rounded-md bg-surface-hover px-2 py-1 text-[11px] font-medium text-foreground transition-colors hover:bg-surface-active focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                                    onclick: move |_| handler.call(action_id.clone()),
                                    "{label}"
                                }
                            }
                            button {
                                r#type: "button",
                                aria_label: translate("toast-dismiss"),
                                class: "shrink-0 cursor-pointer rounded-md px-1.5 py-0.5 text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                                onclick: move |_| on_dismiss.call(dismiss_id.clone()),
                                "×"
                            }
                        }
                    }
                }
            }
        }
    }
}
