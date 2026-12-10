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
pub fn DocSidebar(
    aria_label: String,
    groups: Vec<SidebarGroup>,
    active_slug: String,
    on_select: EventHandler<String>,
) -> Element {
    rsx! {
        aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6 lg:pt-6",
            nav {
                aria_label: "{aria_label}",
                class: "scrollbar-hidden sticky top-24 max-h-[calc(100vh-7.5rem)] overflow-y-auto scroll-py-10 pt-6 pb-12",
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
                                                        "data-sidebar-slug": "{item.slug}",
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
    }
}
