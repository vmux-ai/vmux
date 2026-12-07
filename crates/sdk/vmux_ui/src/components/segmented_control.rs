use crate::cn::cn;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentedControlItem {
    pub id: String,
    pub label: String,
    pub icon: Option<LineIcon>,
}

impl SegmentedControlItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
        }
    }

    pub fn with_icon(mut self, icon: LineIcon) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[component]
pub fn SegmentedControl(
    active: String,
    items: Vec<SegmentedControlItem>,
    onselect: EventHandler<String>,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        div {
            class: cn([
                "inline-flex h-8 shrink-0 items-center gap-0.5 rounded-lg bg-foreground/[0.055] p-0.5",
                class.as_str(),
            ]),
            role: "tablist",
            for item in items {
                button {
                    r#type: "button",
                    role: "tab",
                    aria_selected: item.id == active,
                    class: if item.id == active {
                        "flex h-7 cursor-pointer items-center gap-1.5 rounded-md bg-card px-2.5 text-ui-xs font-semibold text-foreground shadow-xs ring-1 ring-border/70"
                    } else {
                        "flex h-7 cursor-pointer items-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-colors hover:bg-foreground/[0.055] hover:text-foreground"
                    },
                    onclick: move |_| onselect.call(item.id.clone()),
                    if let Some(icon) = item.icon {
                        LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
                    }
                    "{item.label}"
                }
            }
        }
    }
}
