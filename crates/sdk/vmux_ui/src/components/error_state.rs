use dioxus::prelude::*;

use crate::cn::cn;
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};

#[derive(Clone, PartialEq, Props)]
pub struct ErrorStateProps {
    pub message: String,
    #[props(default)]
    pub class: String,
    #[props(default)]
    pub on_retry: Option<EventHandler<MouseEvent>>,
}

#[component]
pub fn ErrorState(props: ErrorStateProps) -> Element {
    let class = cn([
        "flex min-h-32 flex-col items-center justify-center gap-2 px-5 py-6 text-center",
        props.class.as_str(),
    ]);
    rsx! {
        div { class,
            LineIconView { icon: LineIcon::AlertCircle, class: "size-5 text-muted-foreground" }
            div { class: "text-ui-sm font-medium text-foreground", {translate("common-error")} }
            p { class: "m-0 max-w-md text-ui-xs leading-5 text-muted-foreground", "{props.message}" }
            if let Some(on_retry) = props.on_retry {
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Xs,
                    class: "mt-1 gap-1.5",
                    onclick: move |event| on_retry.call(event),
                    LineIconView { icon: LineIcon::RefreshCw, class: "size-3" }
                    {translate("common-retry")}
                }
            }
        }
    }
}

#[component]
pub fn EmptyState(
    title: String,
    #[props(default)] detail: String,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default = rsx! {})] action: Element,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        div { class: cn(["flex flex-col items-center justify-center gap-2 py-12 text-center", class.as_str()]),
            if let Some(icon) = icon {
                LineIconView { icon, class: "size-5 text-muted-foreground/70".to_string() }
            }
            div { class: "text-ui font-medium text-foreground-secondary", "{title}" }
            if !detail.is_empty() {
                div { class: "max-w-sm text-ui-sm text-muted-foreground/75", "{detail}" }
            }
            {action}
        }
    }
}
