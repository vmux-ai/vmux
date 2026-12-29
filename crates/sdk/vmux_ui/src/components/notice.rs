use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[component]
pub fn Notice(
    message: String,
    #[props(default)] kind: NoticeKind,
    #[props(default)] floating: bool,
    #[props(default)] attached: bool,
    #[props(default = rsx! {})] actions: Element,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
) -> Element {
    let position = if floating {
        "fixed bottom-4 right-4 z-50 max-w-sm"
    } else {
        "w-full"
    };
    let surface = if attached {
        "flex items-center gap-3 px-3 py-2 text-sm [&_button]:text-inherit"
    } else {
        "flex items-start gap-3 rounded-lg border px-3.5 py-2.5 text-sm transition-colors duration-150"
    };
    let (kind_surface, kind_color, kind_path) = match kind {
        NoticeKind::Info => (
            "border-border bg-card shadow-xs",
            "text-info",
            "M12 8h.01M12 12v4M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0Z",
        ),
        NoticeKind::Warning => (
            "border-warning-border bg-card shadow-xs",
            "text-warning",
            "M12 9v4M12 17h.01M10.3 3.8 2 18a2 2 0 0 0 1.7 3h16.6a2 2 0 0 0 1.7-3L13.7 3.8a2 2 0 0 0-3.4 0Z",
        ),
        NoticeKind::Error => (
            "border-destructive-border bg-card shadow-xs",
            "text-destructive",
            "M12 8v5M12 16h.01M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0Z",
        ),
    };
    let tone_surface = if attached { "" } else { kind_surface };
    rsx! {
        div {
            class: "{surface} {tone_surface} {position}",
            role: if kind == NoticeKind::Error { "alert" } else { "status" },
            "data-slot": if attached { "composer-notice" } else { "notice" },
            if !attached {
            svg {
                class: "mt-0.5 size-4 shrink-0 {kind_color}",
                view_box: "0 0 24 24", fill: "none", stroke: "currentColor",
                stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round",
                path { d: kind_path }
            }
            }
            div { class: "min-w-0 flex-1 leading-relaxed", "{message}" }
            div { class: "flex shrink-0 items-center gap-1", {actions}
                if let Some(dismiss) = on_dismiss {
                    Button {
                        variant: ButtonVariant::Ghost, size: ButtonSize::Icon,
                        aria_label: translate("common-close"),
                        onclick: move |_| dismiss.call(()),
                        LineIconView { icon: LineIcon::X, class: "size-4".to_string() }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum NoticeKind {
    #[default]
    Info,
    Warning,
    Error,
}
