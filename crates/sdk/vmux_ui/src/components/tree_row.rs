use dioxus::prelude::*;

use crate::components::skeleton::Skeleton;
use crate::file_icon::TypeIcon;
use crate::icon::{LineIcon, LineIconView};

pub const FILE_TREE_ROW_GROUP: &str =
    "group/row flex w-full items-center rounded-md hover:bg-glass-hover";

pub const FILE_TREE_ROW: &str = "flex h-[22px] w-full min-w-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-md px-1 text-left text-muted-foreground group-hover/row:text-foreground";

pub const FILE_TREE_LIST_GROUP: &str = "group/list";

pub const FILE_TREE_ROW_BASE: &str = "relative flex h-[22px] items-center gap-1 rounded-md px-1 cursor-default outline-none focus-visible:ring-2 focus-visible:ring-ring/45 transition-colors duration-100";

pub const FILE_TREE_STICKY_SURFACE: &str = "border-b border-border bg-background/95 backdrop-blur";

pub const FILE_TREE_SCROLLER: &str = "min-h-0 overflow-x-hidden overflow-y-auto";

pub const FILE_TREE_COLUMN: &str = "flex min-w-0 flex-col";

pub const FILE_TREE_CHEVRON_OPEN: &str =
    "h-3 w-3 shrink-0 rotate-90 transition-transform duration-200 ease-out";

pub const FILE_TREE_CHEVRON_CLOSED: &str =
    "h-3 w-3 shrink-0 rotate-0 transition-transform duration-200 ease-out";

pub const SIDEBAR_CARD_CHEVRON_OPEN: &str =
    "h-3.5 w-3.5 shrink-0 pointer-events-none rotate-90 transition-transform duration-200 ease-out";

pub const SIDEBAR_CARD_CHEVRON_CLOSED: &str =
    "h-3.5 w-3.5 shrink-0 pointer-events-none rotate-0 transition-transform duration-200 ease-out";

pub const FILE_TREE_CHILDREN_OPEN: &str = "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-200 ease-out motion-reduce:transition-none";

pub const FILE_TREE_CHILDREN_CLOSED: &str = "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-200 ease-out motion-reduce:transition-none";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TreeRowAccent {
    Plain,
    Active,
    Focus,
    ActiveFocus,
}

impl From<(bool, bool)> for TreeRowAccent {
    fn from((active, focus): (bool, bool)) -> Self {
        match (active, focus) {
            (false, false) => Self::Plain,
            (true, false) => Self::Active,
            (false, true) => Self::Focus,
            (true, true) => Self::ActiveFocus,
        }
    }
}

impl From<TreeRowAccent> for &'static str {
    fn from(accent: TreeRowAccent) -> Self {
        match accent {
            TreeRowAccent::Plain => "text-foreground-secondary hover:bg-surface-hover",
            TreeRowAccent::Active => {
                "[--directory-tint:18%] bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-middle)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-end)_var(--directory-tint),transparent))] text-foreground"
            }
            TreeRowAccent::Focus => {
                "text-foreground-secondary ring-1 ring-inset ring-border-strong group-focus-within/list:bg-surface-selected group-focus-within/list:text-foreground group-focus-within/list:ring-0"
            }
            TreeRowAccent::ActiveFocus => {
                "[--directory-tint:18%] bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-middle)_var(--directory-tint),transparent),color-mix(in_oklab,var(--primary-action-end)_var(--directory-tint),transparent))] text-foreground ring-1 ring-inset ring-border-strong group-focus-within/list:ring-0"
            }
        }
    }
}

#[component]
pub fn FileTree(children: Element) -> Element {
    rsx! {
        div { class: "flex min-h-0 min-w-0 flex-1 flex-col", {children} }
    }
}

#[component]
pub fn FileTreeSkeleton(
    #[props(default = 5)] rows: usize,
    #[props(default)] class: String,
) -> Element {
    let widths = ["w-24", "w-16", "w-28", "w-20", "w-32"];
    rsx! {
        div { class: "flex min-w-0 flex-col {class}", aria_busy: true, "data-vmux-loading-surface": "",
            for index in 0..rows {
                div { class: "flex h-[22px] min-w-0 items-center gap-1 px-2",
                    span { class: "w-3 shrink-0" }
                    LineIconView { icon: LineIcon::File, class: "size-3.5 shrink-0 text-muted-foreground/40" }
                    Skeleton { class: "h-2 max-w-[60%] rounded-sm bg-surface-subtle {widths[index % widths.len()]}" }
                }
            }
        }
    }
}

#[component]
pub fn FileTreeHeader(children: Element) -> Element {
    rsx! {
        div { class: "sticky top-0 z-10 flex h-7 shrink-0 items-center justify-between bg-background/95 px-3 text-ui-xxs font-semibold text-muted-foreground backdrop-blur", {children} }
    }
}

#[component]
pub fn FileTreeScroller(
    #[props(default)] class: String,
    #[props(default)] onscroll: Option<EventHandler<Event<ScrollData>>>,
    children: Element,
) -> Element {
    rsx! {
        div {
            class: "{FILE_TREE_SCROLLER} {class}",
            onscroll: move |event| {
                if let Some(handler) = onscroll {
                    handler.call(event);
                }
            },
            {children}
        }
    }
}

#[component]
pub fn FileTreeRowGroup(children: Element) -> Element {
    rsx! {
        div { class: FILE_TREE_ROW_GROUP, {children} }
    }
}

#[component]
pub fn FileTreeChildren(expanded: bool, children: Element) -> Element {
    let mut opened = use_signal(|| expanded);

    use_effect(use_reactive!(|expanded| {
        if expanded {
            opened.set(true);
        }
    }));

    rsx! {
        div {
            class: if expanded { FILE_TREE_CHILDREN_OPEN } else { FILE_TREE_CHILDREN_CLOSED },
            div { class: "overflow-hidden pt-0.5",
                if opened() {
                    {children}
                }
            }
        }
    }
}

#[component]
pub fn FileTreeRow(
    path: String,
    label: String,
    is_dir: bool,
    #[props(default)] expanded: bool,
    #[props(default)] active: bool,
    #[props(default)] show_dir_icon: bool,
    #[props(default)] depth: u32,
    #[props(default)] emphasis: bool,
    #[props(default)] title: Option<String>,
    #[props(default)] leading: Option<Element>,
    #[props(default = rsx! {})] label_suffix: Element,
    #[props(default = rsx! {})] trailing: Element,
    on_activate: EventHandler<MouseEvent>,
) -> Element {
    let indent = 8 + depth * 12;
    let hint = title.unwrap_or_else(|| path.clone());
    rsx! {
        button {
            r#type: "button",
            title: "{hint}",
            class: if active {
                "flex h-[22px] w-full min-w-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-md bg-surface-active px-1 text-left text-foreground"
            } else {
                FILE_TREE_ROW
            },
            style: "padding-left:{indent}px;",
            onclick: move |event| on_activate.call(event),
            if is_dir {
                LineIconView {
                    icon: LineIcon::ChevronRight,
                    class: if expanded { FILE_TREE_CHEVRON_OPEN } else { FILE_TREE_CHEVRON_CLOSED },
                }
                if show_dir_icon {
                    TypeIcon { path: path.clone(), is_dir: true, class: "h-3.5 w-3.5 shrink-0" }
                }
            } else if let Some(leading) = leading {
                span { class: "w-3 shrink-0" }
                {leading}
            } else {
                span { class: "w-3 shrink-0" }
                TypeIcon { path: path.clone(), is_dir: false, class: "h-3.5 w-3.5 shrink-0" }
            }
            span { class: "flex min-w-0 flex-1 items-center gap-1.5 overflow-hidden",
                span {
                    class: if emphasis {
                        "min-w-0 truncate text-ui font-medium"
                    } else {
                        "min-w-0 truncate text-ui"
                    },
                    "{label}"
                }
                {label_suffix}
            }
            {trailing}
        }
    }
}
