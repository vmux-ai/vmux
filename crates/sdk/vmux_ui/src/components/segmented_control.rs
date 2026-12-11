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
                "inline-flex h-8 shrink-0 items-center gap-0.5 rounded-lg bg-foreground/[0.055] p-0.5 ring-1 ring-inset ring-border/50",
                class.as_str(),
            ]),
            role: "tablist",
            for item in items {
                button {
                    r#type: "button",
                    role: "tab",
                    aria_selected: item.id == active,
                    class: if item.id == active {
                        "flex h-7 cursor-pointer select-none items-center gap-1.5 rounded-md bg-card px-2.5 text-ui-xs font-semibold text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.06)] ring-1 ring-border/75 transition-[background-color,color,box-shadow,transform] duration-150 ease-out active:scale-[0.98] motion-reduce:transition-none"
                    } else {
                        "flex h-7 cursor-pointer select-none items-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-[background-color,color,transform] duration-150 ease-out hover:bg-foreground/[0.05] hover:text-foreground active:scale-[0.98] motion-reduce:transition-none"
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
