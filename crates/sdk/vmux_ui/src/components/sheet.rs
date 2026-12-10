use dioxus::prelude::*;

use crate::cn::cn;
use crate::components::dropdown::{DropdownOpenMode, DropdownToggleIndicator, DropdownTrigger};
use crate::components::tree_row::{SIDEBAR_CARD_CHEVRON_CLOSED, SIDEBAR_CARD_CHEVRON_OPEN};
use crate::icon::{LineIcon, LineIconView};

pub const SHEET_SECTION: &str = "mb-2 flex min-w-0 shrink-0 flex-col rounded-lg bg-chrome-surface p-1 @max-[12rem]:rounded-md @max-[12rem]:p-0.5";

#[component]
pub fn SheetHeaderAction(
    label: String,
    #[props(default)] active: bool,
    #[props(default)] subtle: bool,
    onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    let class = match (active, subtle) {
        (true, _) => {
            "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-full bg-foreground/[0.055] text-foreground"
        }
        (false, true) => {
            "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-full text-muted-foreground opacity-0 transition-[color,opacity] group-hover:opacity-100 focus-visible:opacity-100 hover:text-foreground"
        }
        (false, false) => {
            "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-colors hover:text-foreground"
        }
    };
    rsx! {
        button {
            r#type: "button",
            aria_label: label.clone(),
            class,
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

#[component]
pub fn SheetHeaderChevron(
    expanded: bool,
    label: String,
    #[props(default)] subtle: bool,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    rsx! {
        SheetHeaderAction { label, active: !expanded, subtle, onclick,
            LineIconView {
                icon: LineIcon::ChevronRight,
                class: if expanded { SIDEBAR_CARD_CHEVRON_OPEN } else { SIDEBAR_CARD_CHEVRON_CLOSED },
            }
        }
    }
}

#[component]
pub fn SheetToggleRow(
    label: String,
    expanded: bool,
    onclick: EventHandler<MouseEvent>,
    #[props(default)] title: String,
    #[props(default)] class: String,
    #[props(default)] label_class: String,
    #[props(default = rsx! {})] leading: Element,
) -> Element {
    let row_class = cn([
        "group flex h-8 w-full min-w-0 items-center gap-2 rounded px-2 text-left transition-colors hover:bg-foreground/[0.04] @max-[12rem]:gap-1.5 @max-[12rem]:px-1",
        class.as_str(),
    ]);
    let text_class = cn([
        "truncate-fade min-w-0 flex-1 text-ui-xxs font-medium text-foreground/85",
        label_class.as_str(),
    ]);
    rsx! {
        button {
            r#type: "button",
            title,
            class: row_class,
            aria_expanded: expanded,
            onclick: move |event| onclick.call(event),
            {leading}
            span { class: text_class, "{label}" }
            span {
                class: if expanded {
                    "flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-muted-foreground"
                } else {
                    "flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-foreground/[0.055] text-foreground"
                },
                LineIconView {
                    icon: LineIcon::ChevronRight,
                    class: if expanded { SIDEBAR_CARD_CHEVRON_OPEN } else { SIDEBAR_CARD_CHEVRON_CLOSED },
                }
            }
        }
    }
}

#[component]
pub fn SheetSelectorRow(
    label: String,
    open: bool,
    onclick: EventHandler<()>,
    #[props(default)] on_hover_open: Option<EventHandler<()>>,
    #[props(default)] on_context_open: Option<EventHandler<()>>,
    #[props(default)] title: String,
    #[props(default)] class: String,
    #[props(default)] label_class: String,
    #[props(default = rsx! {})] leading: Element,
) -> Element {
    let row_class = cn([
        "group flex h-8 w-full min-w-0 items-center gap-2 rounded px-2 text-left transition-colors hover:bg-foreground/[0.04] @max-[12rem]:gap-1.5 @max-[12rem]:px-1",
        class.as_str(),
    ]);
    let text_class = cn([
        "truncate-fade min-w-0 flex-1 text-ui-xxs font-medium text-foreground/85",
        label_class.as_str(),
    ]);
    rsx! {
        DropdownTrigger {
            label,
            title,
            class: row_class,
            label_class: text_class,
            open,
            open_mode: DropdownOpenMode::Hover,
            hover_delay_ms: 0,
            on_hover_open,
            on_context_open,
            onclick,
            leading,
            trailing: rsx! { DropdownToggleIndicator { open } },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidePanelEdge {
    #[default]
    Left,
    Right,
    Bottom,
}

#[component]
pub fn SidePanelSurface(
    open: bool,
    #[props(default)] edge: SidePanelEdge,
    #[props(default = 260.0)] size: f32,
    #[props(default)] overlay: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    if !open {
        return rsx! {};
    }
    let position_class = match (overlay, edge) {
        (true, SidePanelEdge::Left) => "fixed inset-y-0 left-0 z-[900] border-r border-border",
        (true, SidePanelEdge::Right) => "fixed inset-y-0 right-0 z-[900] border-l border-border",
        (true, SidePanelEdge::Bottom) => "fixed inset-x-0 bottom-0 z-[900] border-t border-border",
        (false, SidePanelEdge::Left) => "relative h-full shrink-0 border-r border-border",
        (false, SidePanelEdge::Right) => "relative h-full shrink-0 border-l border-border",
        (false, SidePanelEdge::Bottom) => "relative w-full shrink-0 border-t border-border",
    };
    let panel_class = cn([
        "flex min-w-0 flex-col bg-card text-foreground",
        position_class,
        class.as_str(),
    ]);
    let panel_style = match edge {
        SidePanelEdge::Left | SidePanelEdge::Right => format!("width: {size}px;"),
        SidePanelEdge::Bottom => format!("height: {size}px;"),
    };
    rsx! {
        aside {
            class: panel_class,
            style: "{panel_style}",
            {children}
        }
    }
}
