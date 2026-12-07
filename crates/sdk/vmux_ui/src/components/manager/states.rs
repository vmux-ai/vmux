use dioxus::prelude::*;

use crate::components::skeleton::Skeleton;

#[component]
pub fn ManagerSpinner(detail: String) -> Element {
    rsx! {
        div { class: "flex items-center gap-2 text-xs text-muted-foreground",
            span { class: "h-3.5 w-3.5 animate-spin rounded-full border-2 border-muted-foreground/30 border-t-foreground" }
            if !detail.is_empty() {
                span { class: "max-w-44 truncate", "{detail}" }
            }
        }
    }
}

#[component]
pub fn ManagerEmpty(
    title: String,
    detail: String,
    #[props(default = rsx! {})] actions: Element,
) -> Element {
    rsx! {
        div { class: "flex min-h-0 flex-1 flex-col items-center justify-center gap-2 px-3 py-16 text-center",
            div { class: "text-sm text-muted-foreground", "{title}" }
            if !detail.is_empty() {
                div { class: "text-xs text-muted-foreground/70", "{detail}" }
            }
            {actions}
        }
    }
}

#[component]
pub fn ManagerSkeleton() -> Element {
    rsx! {
        div { class: "contents", "data-vmux-loading-surface": "",
        for i in 0..3 {
            div { key: "{i}", class: "flex items-center gap-4 rounded-lg bg-foreground/[0.03] px-4 py-3",
                Skeleton { class: "h-9 w-9 shrink-0 rounded-lg bg-foreground/[0.06]" }
                div { class: "flex min-w-0 flex-1 flex-col gap-1.5",
                    Skeleton { class: "h-3 w-32 bg-foreground/[0.06]" }
                    Skeleton { class: "h-2.5 w-48 bg-foreground/[0.05]" }
                }
            }
        }
        }
    }
}
