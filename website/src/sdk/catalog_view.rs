use dioxus::prelude::*;

use crate::Route;
use crate::i18n::{current_locale, t};
use crate::sidebar::DocSidebar;
use crate::site::{SiteFooter, SiteNav};

use super::catalog::{
    SdkCapabilityFilter, SdkCategory, SdkCrateEntry, all_crates, crates_sidebar_group,
    filter_crates, sdk_guide_sidebar_group,
};
pub use super::catalog_detail::SdkCrateDetail;

#[component]
pub fn SdkCratesIndex() -> Element {
    let locale = current_locale();
    let mut query = use_signal(String::new);
    let mut selected_category = use_signal(|| None::<SdkCategory>);
    let mut selected_capability = use_signal(|| SdkCapabilityFilter::All);

    let total_count = all_crates().len();
    let filtered = filter_crates(&query(), selected_category(), selected_capability());
    let result_count = filtered.len();

    let sidebar_sections = vec![
        sdk_guide_sidebar_group(locale),
        crates_sidebar_group(locale, None, true, true),
    ];

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        div { class: "flex flex-wrap items-center gap-2 font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            Link {
                                class: "text-text-faint no-underline transition-colors hover:text-text",
                                to: Route::sdk(locale),
                                "{t(\"nav-framework\")}"
                            }
                            span { "/" }
                            span { "{t(\"sdk-crates-kicker\")}" }
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"sdk-crates-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"sdk-crates-subtitle\")}"
                        }
                        div { class: "mt-6 flex flex-wrap items-center gap-2.5",
                            span { class: "inline-flex items-center gap-1.5 rounded-full border border-border bg-surface/60 px-3 py-1 font-mono text-xs text-text-muted",
                                span { class: "font-semibold text-text", "{total_count}" }
                                span { "{t(\"sdk-crates-nav-group\")}" }
                            }
                            span { class: "inline-flex items-center rounded-full border border-border bg-surface/60 px-3 py-1 font-mono text-xs text-text-muted",
                                "{t(\"sdk-crates-cap-dual-license\")}"
                            }
                            Link {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-3.5 py-1 text-xs font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                to: Route::sdk(locale),
                                "← {t(\"sdk-crates-nav-guide\")}"
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    DocSidebar {
                        aria_label: t("sdk-crates-nav-all").to_string(),
                        groups: Vec::new(),
                        active_slug: String::new(),
                        on_select: move |_| {},
                        extra_sections: sidebar_sections,
                    }

                    div { class: "min-w-0 py-10 sm:py-12",
                        div { class: "space-y-4",
                            div { class: "relative",
                                svg {
                                    class: "pointer-events-none absolute left-3.5 top-1/2 size-4 -translate-y-1/2 text-text-faint",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    "aria-hidden": "true",
                                    circle { cx: "11", cy: "11", r: "8" }
                                    line { x1: "21", y1: "21", x2: "16.65", y2: "16.65" }
                                }
                                input {
                                    r#type: "search",
                                    "data-sdk-crates-search": "",
                                    aria_label: "{t(\"sdk-crates-search-placeholder\")}",
                                    placeholder: "{t(\"sdk-crates-search-placeholder\")}",
                                    value: "{query}",
                                    class: "w-full rounded-xl border border-border bg-surface/60 py-2.5 pl-10 pr-4 text-sm text-text placeholder:text-text-faint focus:border-border-strong focus:bg-surface focus:outline-none focus-visible:ring-1 focus-visible:ring-text/30",
                                    oninput: move |evt| query.set(evt.value()),
                                }
                            }

                            div {
                                role: "tablist",
                                aria_label: "{t(\"sdk-crates-nav-group\")}",
                                class: "flex flex-wrap items-center gap-1.5",
                                CategoryTabButton {
                                    label: t("sdk-crates-cat-all").to_string(),
                                    count: total_count,
                                    active: selected_category().is_none(),
                                    onselect: move |_| selected_category.set(None),
                                }
                                for &cat in SdkCategory::ALL {
                                    CategoryTabButton {
                                        key: "{cat.slug()}",
                                        label: t(cat.i18n_key()).to_string(),
                                        count: cat.count(),
                                        active: selected_category() == Some(cat),
                                        onselect: move |_| selected_category.set(Some(cat)),
                                    }
                                }
                            }

                            div { class: "flex flex-wrap items-center justify-between gap-3 border-b border-border pb-4",
                                div { class: "flex flex-wrap items-center gap-1.5",
                                    for &cap in SdkCapabilityFilter::ALL {
                                        CapabilityPill {
                                            key: "{cap.i18n_key()}",
                                            label: t(cap.i18n_key()).to_string(),
                                            active: selected_capability() == cap,
                                            onselect: move |_| selected_capability.set(cap),
                                        }
                                    }
                                }
                                span { class: "font-mono text-xs text-text-faint",
                                    "{result_count} / {total_count}"
                                }
                            }
                        }

                        if filtered.is_empty() {
                            div { class: "mt-10 rounded-2xl border border-border bg-surface/50 px-6 py-12 text-center",
                                p { class: "text-base font-semibold text-text",
                                    "{t(\"sdk-crates-empty-title\")}"
                                }
                                p { class: "mx-auto mt-2 max-w-md text-sm text-text-muted",
                                    "{t(\"sdk-crates-empty-desc\")}"
                                }
                                button {
                                    r#type: "button",
                                    class: "action-spring mt-5 inline-flex items-center rounded-full border border-border-strong bg-bg px-4 py-1.5 text-xs font-medium text-text hover:bg-surface",
                                    onclick: move |_| {
                                        query.set(String::new());
                                        selected_category.set(None);
                                        selected_capability.set(SdkCapabilityFilter::All);
                                    },
                                    "{t(\"sdk-crates-reset-filters\")}"
                                }
                            }
                        } else {
                            div {
                                "data-sdk-crates-grid": "",
                                class: "mt-6 grid gap-3.5 sm:grid-cols-2",
                                for entry in filtered {
                                    CrateSummaryCard {
                                        key: "{entry.name}",
                                        entry,
                                    }
                                }
                            }
                        }
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[component]
fn CategoryTabButton(
    label: String,
    count: usize,
    active: bool,
    onselect: EventHandler<()>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            role: "tab",
            aria_selected: if active { "true" } else { "false" },
            class: if active {
                "action-spring inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-text/[0.10] px-3 py-1.5 text-xs font-medium text-text"
            } else {
                "action-spring inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-surface/50 px-3 py-1.5 text-xs font-medium text-text-muted hover:bg-text/[0.06] hover:text-text"
            },
            onclick: move |_| onselect.call(()),
            span { "{label}" }
            span { class: "font-mono text-[10px] text-text-faint", "{count}" }
        }
    }
}

#[component]
fn CapabilityPill(label: String, active: bool, onselect: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            aria_pressed: if active { "true" } else { "false" },
            class: if active {
                "action-spring inline-flex cursor-pointer items-center rounded-full border border-border-strong bg-text/[0.09] px-3 py-1 text-xs font-medium text-text"
            } else {
                "action-spring inline-flex cursor-pointer items-center rounded-full border border-border bg-bg px-3 py-1 text-xs text-text-muted hover:border-border-strong hover:text-text"
            },
            onclick: move |_| onselect.call(()),
            "{label}"
        }
    }
}

#[component]
fn CrateSummaryCard(entry: &'static SdkCrateEntry) -> Element {
    let locale = current_locale();
    let category_label = t(entry.category.i18n_key());
    let depth_label = t("sdk-crates-depth-label");

    rsx! {
        Link {
            to: Route::sdk_crate_detail(locale, entry.name),
            "data-sdk-crate-card": "{entry.name}",
            class: "action-spring group flex flex-col justify-between rounded-xl border border-border bg-surface/55 p-4 no-underline hover:border-border-strong hover:bg-surface",
            div {
                div { class: "flex items-start justify-between gap-2",
                    span { class: "font-mono text-sm font-semibold text-text group-hover:text-link",
                        "{entry.name}"
                    }
                    span { class: "shrink-0 rounded-md bg-text/[0.05] px-1.5 py-0.5 font-mono text-[10px] text-text-faint",
                        "{depth_label} {entry.sdk_depth}"
                    }
                }
                p { class: "mt-1.5 line-clamp-2 text-xs leading-relaxed text-text-muted",
                    "{entry.description}"
                }
            }
            div { class: "mt-3.5 flex flex-wrap items-center justify-between gap-2 pt-2.5 border-t border-border/60",
                span { class: "font-mono text-[10px] uppercase tracking-[0.08em] text-text-faint",
                    "{category_label}"
                }
                CrateCapabilityBadges { entry }
            }
        }
    }
}

#[component]
pub(super) fn CrateCapabilityBadges(entry: &'static SdkCrateEntry) -> Element {
    rsx! {
        div { class: "flex flex-wrap items-center gap-1",
            if entry.headless {
                span {
                    class: "rounded-md px-1.5 py-0.5 font-mono text-[10px] font-medium",
                    style: "background:var(--success-bg);color:var(--success);",
                    "{t(\"sdk-crates-cap-headless\")}"
                }
            }
            if entry.has_ui {
                span {
                    class: "rounded-md px-1.5 py-0.5 font-mono text-[10px] font-medium",
                    style: "background:var(--info-bg);color:var(--info);",
                    "{t(\"sdk-crates-cap-ui\")}"
                }
            }
            if entry.has_tui {
                span {
                    class: "rounded-md px-1.5 py-0.5 font-mono text-[10px] font-medium",
                    style: "background:var(--warning-bg);color:var(--warning);",
                    "{t(\"sdk-crates-cap-tui\")}"
                }
            }
            if entry.wasm {
                span {
                    class: "rounded-md bg-text/[0.06] px-1.5 py-0.5 font-mono text-[10px] font-medium text-text-muted",
                    "{t(\"sdk-crates-cap-wasm\")}"
                }
            }
        }
    }
}
