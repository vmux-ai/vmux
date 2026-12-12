use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TagTone {
    #[default]
    Neutral,
    Primary,
    Success,
    Info,
    Warning,
    Destructive,
}

impl TagTone {
    fn class(self) -> &'static str {
        match self {
            Self::Neutral => "bg-surface-subtle text-foreground ring-border",
            Self::Primary => "bg-primary-subtle text-foreground ring-primary-border",
            Self::Success => "bg-success-subtle text-success ring-success-border",
            Self::Info => "bg-info-subtle text-info ring-info-border",
            Self::Warning => "bg-warning-subtle text-warning ring-warning-border",
            Self::Destructive => "bg-destructive-subtle text-destructive ring-destructive-border",
        }
    }
}

#[component]
pub fn Tag(
    label: String,
    #[props(default)] tone: TagTone,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default)] on_remove: Option<EventHandler<()>>,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        span {
            "data-slot": "tag",
            class: cn([
                "inline-flex h-6 shrink-0 items-center gap-1.5 rounded-md px-2 text-ui-xs font-medium ring-1 ring-inset transition-colors duration-150",
                tone.class(),
                class.as_str(),
            ]),
            if let Some(icon) = icon {
                LineIconView { icon, class: "size-3 shrink-0".to_string() }
            }
            span { class: "truncate", "{label}" }
            if let Some(handler) = on_remove {
                button {
                    r#type: "button",
                    aria_label: translate("common-remove"),
                    class: "-mr-0.5 inline-flex size-4 shrink-0 cursor-pointer items-center justify-center rounded opacity-70 transition-opacity hover:opacity-100 focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                    onclick: move |_| handler.call(()),
                    LineIconView { icon: LineIcon::X, class: "size-3".to_string() }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn TagDemo() -> Element {
        rsx! { Tag { label: "Rust".to_string(), tone: TagTone::Info, on_remove: move |_| {} } }
    }

    #[test]
    fn tag_renders_label_and_remove_button() {
        let mut dom = VirtualDom::new(TagDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("Rust"), "{html}");
        assert!(html.contains("<button"), "{html}");
    }
}
