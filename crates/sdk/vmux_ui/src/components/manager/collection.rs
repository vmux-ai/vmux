use dioxus::prelude::*;

use crate::cn::cn;
use crate::components::badge::Badge;
use crate::components::dropdown::{DropdownOption, DropdownSelector};
use crate::components::page::PageContent;
use crate::components::skeleton::Skeleton;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::navigation::NavigationGesture;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum ManagerTone {
    #[default]
    Neutral,
    Primary,
    Green,
    Amber,
}

impl ManagerTone {
    pub fn for_runtime(runtime: &str) -> Self {
        match runtime {
            "native" => Self::Green,
            "node" => Self::Primary,
            "python" => Self::Amber,
            _ => Self::Neutral,
        }
    }

    fn classes(self) -> &'static str {
        match self {
            Self::Neutral => "bg-foreground/[0.06] text-muted-foreground ring-foreground/10",
            Self::Primary => "bg-primary/10 text-primary ring-primary/20",
            Self::Green => "bg-success/10 text-success ring-success/20",
            Self::Amber => "bg-amber-400/10 text-amber-700 dark:text-amber-300 ring-amber-400/20",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum ManagerButtonVariant {
    #[default]
    Primary,
    Secondary,
    Danger,
    Ghost,
}

impl ManagerButtonVariant {
    fn classes(self) -> &'static str {
        match self {
            Self::Primary => {
                "vmux-primary-action text-primary ring-transparent hover:bg-foreground/[0.04]"
            }
            Self::Secondary => {
                "bg-foreground/[0.05] text-foreground/80 ring-foreground/10 hover:bg-foreground/[0.09]"
            }
            Self::Danger => {
                "bg-foreground/[0.05] text-foreground/70 ring-foreground/10 hover:bg-ansi-1/15 hover:text-ansi-1"
            }
            Self::Ghost => {
                "text-muted-foreground ring-transparent hover:bg-foreground/[0.08] hover:text-foreground"
            }
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ManagerView {
    #[default]
    List,
    Grid,
}

#[component]
pub fn ManagerViewToggle(
    view: ManagerView,
    list_label: String,
    grid_label: String,
    #[props(default = LineIcon::Grid2X2)] grid_icon: LineIcon,
    onchange: EventHandler<ManagerView>,
) -> Element {
    rsx! {
        div { class: "flex items-center gap-0.5",
            button {
                r#type: "button",
                aria_label: list_label.clone(),
                title: list_label,
                aria_pressed: view == ManagerView::List,
                class: if view == ManagerView::List {
                    "flex size-6 items-center justify-center rounded text-foreground"
                } else {
                    "flex size-6 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-foreground/[0.05] hover:text-foreground"
                },
                onclick: move |_| onchange.call(ManagerView::List),
                LineIconView { icon: LineIcon::List, class: "size-3.5" }
            }
            button {
                r#type: "button",
                aria_label: grid_label.clone(),
                title: grid_label,
                aria_pressed: view == ManagerView::Grid,
                class: if view == ManagerView::Grid {
                    "flex size-6 items-center justify-center rounded text-foreground"
                } else {
                    "flex size-6 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-foreground/[0.05] hover:text-foreground"
                },
                onclick: move |_| onchange.call(ManagerView::Grid),
                LineIconView { icon: grid_icon, class: "size-3.5" }
            }
        }
    }
}

#[component]
pub fn ManagerList(children: Element, #[props(default)] class: String) -> Element {
    let content_class = if class.is_empty() {
        "mx-auto flex w-full max-w-5xl flex-col gap-3".to_string()
    } else {
        class
    };
    rsx! {
        PageContent { content_class, {children} }
    }
}

#[component]
pub fn ManagerSection(label: String, count: usize, children: Element) -> Element {
    rsx! {
        section { class: "flex flex-col gap-2",
            header { class: "flex items-center gap-2 px-1",
                h2 { class: "text-[11px] font-semibold text-foreground/80", "{label}" }
                span { class: "text-[10px] tabular-nums text-muted-foreground/55", "{count}" }
            }
            {children}
        }
    }
}

#[component]
pub fn ManagerCollection(
    view: ManagerView,
    #[props(default)] grid_size: ManagerGridSize,
    children: Element,
) -> Element {
    let class = match (view, grid_size) {
        (ManagerView::Grid, ManagerGridSize::Compact) => {
            "grid grid-cols-[repeat(auto-fill,minmax(min(12rem,100%),1fr))] gap-2"
        }
        (ManagerView::Grid, ManagerGridSize::Comfortable) => {
            "grid grid-cols-[repeat(auto-fill,minmax(min(16rem,100%),1fr))] gap-2"
        }
        (ManagerView::List, _) => "flex flex-col gap-2",
    };
    rsx! {
        div { class, {children} }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ManagerGridSize {
    #[default]
    Compact,
    Comfortable,
}

#[component]
pub fn ManagerRow(
    icon: Element,
    title: String,
    subtitle: String,
    meta: Element,
    actions: Element,
    #[props(default = rsx! {})] details: Element,
    #[props(default = true)] show_icon: bool,
    #[props(default = true)] icon_surface: bool,
    #[props(default)] selected: bool,
    #[props(default)] disabled: bool,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] onselect: Option<EventHandler<NavigationGesture>>,
) -> Element {
    let interactive = onselect.is_some();
    let class = match (interactive, selected) {
        (_, true) => {
            "group flex items-center gap-2.5 rounded-lg bg-primary/[0.09] px-3 py-2.5 shadow-[inset_2px_0_0_var(--primary)] transition-colors sm:gap-4 sm:px-4 sm:py-3"
        }
        (true, false) => {
            "group flex cursor-pointer items-center gap-2.5 rounded-lg bg-foreground/[0.03] px-3 py-2.5 transition-colors hover:bg-foreground/[0.065] sm:gap-4 sm:px-4 sm:py-3"
        }
        (false, false) => {
            "group flex items-center gap-2.5 rounded-lg bg-foreground/[0.03] px-3 py-2.5 transition-colors hover:bg-foreground/[0.065] sm:gap-4 sm:px-4 sm:py-3"
        }
    };
    rsx! {
        div {
            class,
            role: if interactive { "button" } else { "group" },
            tabindex: if interactive && !disabled { "0" } else { "-1" },
            aria_selected: selected,
            aria_disabled: disabled,
            aria_label,
            onclick: move |event| {
                if disabled {
                    return;
                }
                if let Some(handler) = &onselect {
                    handler.call(NavigationGesture::from_mouse(&event));
                }
            },
            onkeydown: move |event| {
                if disabled || !interactive {
                    return;
                }
                let activate = event.key() == Key::Enter
                    || matches!(event.key(), Key::Character(key) if key == " ");
                if !activate {
                    return;
                }
                event.prevent_default();
                if let Some(handler) = &onselect {
                    handler.call(NavigationGesture::default());
                }
            },
            if show_icon {
                div { class: if icon_surface {
                        "flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-foreground/[0.065]"
                    } else {
                        "flex h-9 w-9 shrink-0 items-center justify-center"
                    },
                    {icon}
                }
            }
            div { class: "flex min-w-0 flex-1 flex-col gap-1",
                div { class: "flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5",
                    span { class: "truncate font-medium text-foreground/95", "{title}" }
                    {meta}
                }
                if !subtitle.is_empty() {
                    span { class: "truncate text-xs text-muted-foreground/70", "{subtitle}" }
                }
                {details}
            }
            div {
                class: "flex shrink-0 items-center gap-2",
                onclick: move |event| event.stop_propagation(),
                onkeydown: move |event| event.stop_propagation(),
                {actions}
            }
        }
    }
}

#[component]
pub fn ManagerCard(
    icon: Element,
    title: String,
    subtitle: String,
    meta: Element,
    actions: Element,
    #[props(default = rsx! {})] details: Element,
    #[props(default = true)] show_icon: bool,
    #[props(default = true)] icon_surface: bool,
    #[props(default)] selected: bool,
    #[props(default)] disabled: bool,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] onselect: Option<EventHandler<NavigationGesture>>,
) -> Element {
    let keyboard_select = onselect;
    let interactive = onselect.is_some();
    let class = match (interactive, selected) {
        (_, true) => {
            "group flex min-h-28 min-w-0 flex-col rounded-xl bg-primary/[0.09] p-3 shadow-[inset_2px_0_0_var(--primary)] transition-colors"
        }
        (true, false) => {
            "group flex min-h-28 min-w-0 cursor-pointer flex-col rounded-xl bg-foreground/[0.03] p-3 transition-colors hover:bg-foreground/[0.06]"
        }
        (false, false) => {
            "group flex min-h-28 min-w-0 flex-col rounded-xl bg-foreground/[0.03] p-3 transition-colors hover:bg-foreground/[0.06]"
        }
    };
    rsx! {
        div {
            class,
            role: if interactive { "button" } else { "group" },
            tabindex: if interactive && !disabled { "0" } else { "-1" },
            aria_selected: selected,
            aria_disabled: disabled,
            aria_label,
            onclick: move |event| {
                if !disabled && let Some(handler) = onselect {
                    handler.call(NavigationGesture::from_mouse(&event));
                }
            },
            onkeydown: move |event| {
                if disabled || !interactive {
                    return;
                }
                let activate = event.key() == Key::Enter
                    || matches!(event.key(), Key::Character(key) if key == " ");
                if !activate {
                    return;
                }
                event.prevent_default();
                if let Some(handler) = keyboard_select {
                    handler.call(NavigationGesture::default());
                }
            },
            div { class: "flex min-w-0 items-start gap-3",
                if show_icon {
                    div { class: if icon_surface {
                            "flex size-10 shrink-0 items-center justify-center rounded-lg bg-foreground/[0.065]"
                        } else {
                            "flex size-10 shrink-0 items-center justify-center"
                        },
                        {icon}
                    }
                }
                div { class: "min-w-0 flex-1",
                    div { class: "truncate font-medium text-foreground/95", "{title}" }
                    if !subtitle.is_empty() {
                        div { class: "mt-0.5 truncate text-xs text-muted-foreground/70", "{subtitle}" }
                    }
                }
                div {
                    class: "flex shrink-0 items-center gap-2",
                    onclick: move |event| event.stop_propagation(),
                    onkeydown: move |event| event.stop_propagation(),
                    {actions}
                }
            }
            div { class: "mt-3 flex min-w-0 flex-wrap items-center gap-1.5",
                {meta}
            }
            {details}
        }
    }
}

#[component]
pub fn ManagerItem(
    view: ManagerView,
    icon: Element,
    title: String,
    subtitle: String,
    meta: Element,
    actions: Element,
    #[props(default = rsx! {})] details: Element,
    #[props(default)] selected: bool,
    #[props(default)] disabled: bool,
    #[props(default)] aria_label: Option<String>,
    #[props(default)] onselect: Option<EventHandler<NavigationGesture>>,
) -> Element {
    if view == ManagerView::Grid {
        rsx! { ManagerCard { icon_surface: false, icon, title, subtitle, meta, actions, details, selected, disabled, aria_label, onselect } }
    } else {
        rsx! { ManagerRow { icon_surface: false, icon, title, subtitle, meta, actions, details, selected, disabled, aria_label, onselect } }
    }
}

#[component]
pub fn ManagerDetails(
    icon: Element,
    title: String,
    subtitle: String,
    children: Element,
    actions: Element,
    #[props(default = true)] show_icon: bool,
    onclose: EventHandler<MouseEvent>,
) -> Element {
    rsx! {
        aside { class: "flex min-h-0 w-full shrink-0 flex-col bg-background max-md:absolute max-md:inset-0 max-md:z-20 md:w-[min(21rem,45%)] md:bg-foreground/[0.018]",
            header { class: "flex shrink-0 items-start gap-3 p-4",
                if show_icon {
                    div { class: "flex size-9 shrink-0 items-center justify-center", {icon} }
                }
                div { class: "min-w-0 flex-1",
                    h2 { class: "truncate text-sm font-semibold text-foreground", "{title}" }
                    if !subtitle.is_empty() {
                        div { class: "mt-0.5 truncate text-xs text-muted-foreground/70", "{subtitle}" }
                    }
                }
                button {
                    r#type: "button",
                    class: "flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-foreground/[0.07] hover:text-foreground",
                    aria_label: translate("common-close"),
                    onclick: move |event| onclose.call(event),
                    LineIconView { icon: LineIcon::X, class: "size-3.5" }
                }
            }
            div { class: "min-h-0 flex-1 overflow-y-auto px-4 pb-4", {children} }
            footer { class: "flex shrink-0 flex-wrap items-center justify-end gap-2 px-4 pb-4 pt-2",
                {actions}
            }
        }
    }
}

#[component]
pub fn ManagerThumbnail(src: Option<String>, fallback: String) -> Element {
    rsx! {
        if let Some(src) = src.filter(|src| !src.is_empty()) {
            img {
                class: "h-6 w-6 rounded object-contain",
                src,
                draggable: "false",
            }
        } else {
            span { class: "font-mono text-[10px] text-muted-foreground", "{fallback}" }
        }
    }
}

#[component]
pub fn ManagerBadge(
    #[props(default)] tone: ManagerTone,
    #[props(default = true)] uppercase: bool,
    children: Element,
) -> Element {
    let typography = if uppercase {
        "uppercase tracking-wide"
    } else {
        "tracking-normal"
    };
    rsx! {
        Badge { class: cn(["rounded-full px-2 py-0.5 text-[10px] font-medium ring-1 ring-inset", typography, tone.classes()]),
            {children}
        }
    }
}

#[component]
pub fn ManagerButton(
    #[props(default)] variant: ManagerButtonVariant,
    #[props(default)] disabled: bool,
    onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    rsx! {
        button {
            class: "shrink-0 rounded-lg px-3 py-1.5 text-xs font-medium ring-1 ring-inset transition-colors disabled:pointer-events-none disabled:opacity-50 {variant.classes()}",
            disabled,
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerSelectItem {
    pub value: String,
    pub label: String,
}

#[component]
pub fn ManagerSelect(
    items: Vec<ManagerSelectItem>,
    value: Option<String>,
    placeholder: String,
    #[props(default)] disabled: bool,
    onselect: EventHandler<String>,
) -> Element {
    let mut open = use_signal(|| false);
    let selected = value.unwrap_or_default();
    let empty = items.is_empty();
    let label = items
        .iter()
        .find(|item| item.value == selected)
        .map(|item| item.label.clone())
        .unwrap_or_else(|| placeholder.clone());
    let disabled = disabled || empty;

    rsx! {
        DropdownSelector {
            label,
            open: open(),
            active: !selected.is_empty(),
            disabled,
            class: "min-w-0".to_string(),
            trigger_class: "w-full min-w-24 justify-between bg-foreground/[0.045] px-2.5 text-foreground hover:bg-foreground/[0.075]".to_string(),
            popup_class: "max-h-80 min-w-40 overflow-y-auto p-1".to_string(),
            on_open_change: move |next| open.set(next),
            on_dismiss: move |_| open.set(false),
            for item in items {
                {
                    let item_selected = item.value == selected;
                    rsx! {
                        DropdownOption {
                            key: "{item.value}",
                            label: item.label,
                            selected: item_selected,
                            onclick: move |_| {
                                open.set(false);
                                onselect.call(item.value.clone());
                            },
                        }
                    }
                }
            }
        }
    }
}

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
