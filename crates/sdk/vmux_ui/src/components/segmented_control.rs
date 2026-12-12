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
    let count = items.len();
    let active_index = items.iter().position(|item| item.id == active);
    let thumb_style = active_index
        .filter(|_| count > 0)
        .map(|idx| format!("width:calc((100% - 4px) / {count});--vmux-seg-idx:{idx};"));
    rsx! {
        div {
            class: cn([
                "relative inline-grid h-8 shrink-0 auto-cols-fr grid-flow-col items-center rounded-lg bg-foreground/[0.055] p-0.5 ring-1 ring-inset ring-border/70",
                class.as_str(),
            ]),
            role: "tablist",
            if let Some(thumb_style) = thumb_style {
                span {
                    "aria-hidden": "true",
                    "data-slot": "segmented-thumb",
                    class: "pointer-events-none absolute top-0.5 bottom-0.5 start-0.5 rounded-md bg-popover shadow-[0_1px_2px_rgba(0,0,0,0.08)] ring-1 ring-border/80 [transform:translateX(calc(var(--vmux-seg-idx)*100%))] rtl:[transform:translateX(calc(var(--vmux-seg-idx)*-100%))] transition-transform duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none dark:bg-card",
                    style: "{thumb_style}",
                }
            }
            for item in items {
                button {
                    key: "{item.id}",
                    r#type: "button",
                    role: "tab",
                    aria_selected: item.id == active,
                    class: if item.id == active {
                        "relative z-10 flex h-7 cursor-pointer select-none items-center justify-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-foreground transition-colors duration-150 ease-out focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 motion-reduce:transition-none"
                    } else {
                        "relative z-10 flex h-7 cursor-pointer select-none items-center justify-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-colors duration-150 ease-out hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 motion-reduce:transition-none"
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
