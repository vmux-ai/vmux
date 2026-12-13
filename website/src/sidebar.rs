use dioxus::prelude::*;

use crate::icons::DocIcon;
use crate::site::{SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE};

#[derive(Clone, PartialEq, Eq)]
pub struct SidebarItem {
    pub slug: String,
    pub icon_slug: Option<String>,
    pub label: String,
    pub nested: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SidebarSubgroup {
    pub label: Option<String>,
    pub icon_slug: Option<String>,
    pub rail: bool,
    pub items: Vec<SidebarItem>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SidebarGroup {
    pub label: Option<String>,
    pub subgroups: Vec<SidebarSubgroup>,
}

#[component]
fn SidebarGroupsList(
    groups: Vec<SidebarGroup>,
    active_slug: String,
    emit_data_attr: bool,
    on_select: EventHandler<String>,
) -> Element {
    rsx! {
        for group in groups {
            div { class: "mb-6 last:mb-0",
                if let Some(group_label) = group.label {
                    p { class: "mb-2 px-3 font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "{group_label}"
                    }
                }
                for subgroup in group.subgroups {
                    div { class: "mb-3.5 last:mb-0",
                        if let Some(sub_label) = subgroup.label {
                            div { class: "mb-1.5 flex items-center gap-2 px-3 text-xs font-medium text-text-muted",
                                if let Some(icon_slug) = subgroup.icon_slug {
                                    DocIcon { slug: icon_slug }
                                }
                                span { class: "truncate", "{sub_label}" }
                            }
                        }
                        ul {
                            class: if subgroup.rail {
                                "ml-3 space-y-0.5 border-l border-border pl-2"
                            } else {
                                "space-y-0.5"
                            },
                            for item in subgroup.items {
                                {
                                    let is_active = active_slug == item.slug;
                                    let click_slug = item.slug.clone();
                                    let compact = subgroup.rail || item.nested;
                                    let data_slug = emit_data_attr.then_some(item.slug.clone());
                                    rsx! {
                                        li {
                                            class: if item.nested && !subgroup.rail {
                                                "ml-4 border-l border-border pl-2"
                                            } else {
                                                ""
                                            },
                                            a {
                                                class: if is_active {
                                                    SIDEBAR_LINK_ACTIVE
                                                } else {
                                                    SIDEBAR_LINK_IDLE
                                                },
                                                href: "#{item.slug}",
                                                "data-sidebar-slug": data_slug,
                                                onclick: move |_| on_select.call(click_slug.clone()),
                                                if let Some(icon_slug) = item.icon_slug {
                                                    DocIcon { slug: icon_slug }
                                                }
                                                span {
                                                    class: if compact {
                                                        "truncate text-xs"
                                                    } else {
                                                        "truncate"
                                                    },
                                                    "{item.label}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn SpyDocSidebar(
    aria_label: String,
    groups: Vec<SidebarGroup>,
    selector: &'static str,
    initial_slug: String,
) -> Element {
    let mut active_slug = use_signal(move || initial_slug);
    crate::hooks::use_section_spy(selector, active_slug);
    let current_slug = active_slug();
    rsx! {
        DocSidebar {
            aria_label,
            groups,
            active_slug: current_slug,
            on_select: move |slug| active_slug.set(slug),
        }
    }
}

#[component]
pub fn DocSidebar(
    aria_label: String,
    groups: Vec<SidebarGroup>,
    active_slug: String,
    on_select: EventHandler<String>,
) -> Element {
    let popup = crate::hooks::use_popup("mobile-section-nav-root");
    let active_label = groups
        .iter()
        .flat_map(|g| g.subgroups.iter())
        .flat_map(|s| s.items.iter())
        .find(|item| item.slug == active_slug)
        .or_else(|| {
            groups
                .first()
                .and_then(|g| g.subgroups.first())
                .and_then(|s| s.items.first())
        })
        .map(|item| item.label.clone())
        .unwrap_or_else(|| aria_label.clone());

    rsx! {
        div {
            id: "mobile-section-nav-root",
            class: "sticky top-[4.25rem] z-30 -mx-6 border-b border-border bg-bg/90 px-6 py-2.5 backdrop-blur-md lg:hidden",
            button {
                r#type: "button",
                "data-mobile-section-nav": "",
                aria_expanded: if popup.is_open() { "true" } else { "false" },
                aria_label: "{aria_label}",
                class: "flex w-full cursor-pointer items-center justify-between gap-2 rounded-xl border border-border bg-surface/70 px-3.5 py-2 text-left text-xs font-medium text-text transition-colors hover:border-border-strong",
                onclick: move |_| popup.toggle(),
                span { class: "flex min-w-0 items-center gap-2",
                    svg {
                        class: "size-3.5 shrink-0 text-text-muted",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        line { x1: "3", y1: "6", x2: "21", y2: "6" }
                        line { x1: "3", y1: "12", x2: "15", y2: "12" }
                        line { x1: "3", y1: "18", x2: "18", y2: "18" }
                    }
                    span { class: "truncate", "{active_label}" }
                }
                svg {
                    class: if popup.is_open() {
                        "size-3.5 shrink-0 rotate-180 text-text-muted transition-transform duration-150"
                    } else {
                        "size-3.5 shrink-0 text-text-muted transition-transform duration-150"
                    },
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    "aria-hidden": "true",
                    polyline { points: "6 9 12 15 18 9" }
                }
            }
            if popup.is_open() {
                nav {
                    aria_label: "{aria_label}",
                    class: "mt-2 max-h-[65vh] overflow-y-auto rounded-2xl border border-border-strong bg-surface/95 p-3 shadow-xl backdrop-blur-xl",
                    SidebarGroupsList {
                        groups: groups.clone(),
                        active_slug: active_slug.clone(),
                        emit_data_attr: false,
                        on_select: move |slug| {
                            popup.close();
                            on_select.call(slug);
                        },
                    }
                }
            }
        }

        aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6 lg:pt-6",
            nav {
                aria_label: "{aria_label}",
                class: "scrollbar-hidden sticky top-24 max-h-[calc(100vh-7.5rem)] overflow-y-auto scroll-py-10 pt-6 pb-12",
                SidebarGroupsList {
                    groups,
                    active_slug,
                    emit_data_attr: true,
                    on_select,
                }
            }
        }
    }
}
