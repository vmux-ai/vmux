use dioxus::prelude::*;

use crate::components::error_state::EmptyState;
use crate::components::progress::LoadingIcon;
use crate::components::skeleton::Skeleton;

#[component]
pub fn ManagerSpinner(detail: String) -> Element {
    rsx! {
        div { class: "flex items-center gap-2 text-ui-sm text-muted-foreground",
            LoadingIcon { class: "size-3.5".to_string() }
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
        EmptyState {
            title,
            detail,
            action: actions,
            class: "min-h-0 flex-1 px-3 py-16".to_string(),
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
