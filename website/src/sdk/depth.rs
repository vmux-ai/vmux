use dioxus::prelude::*;

use crate::i18n::t;
use crate::mdx::render::InlineText;
use crate::site::run_prompt_deep_link;

use super::sections::ArchitectureDiagram;

const DEPTH_LEVELS: &[(&str, &str, &str)] = &[
    ("l1", "L1", "fw-depth-l1-tab"),
    ("l2", "L2", "fw-depth-l2-tab"),
    ("l3", "L3", "fw-depth-l3-tab"),
    ("l4", "L4", "fw-depth-l4-tab"),
];

const SHIP_STAGES: &[(&str, &str, &str)] = &[
    ("01", "fw-ship-s1-title", "fw-ship-s1-body"),
    ("02", "fw-ship-s2-title", "fw-ship-s2-body"),
    ("03", "fw-ship-s3-title", "fw-ship-s3-body"),
    ("04", "fw-ship-s4-title", "fw-ship-s4-body"),
    ("05", "fw-ship-s5-title", "fw-ship-s5-body"),
    ("06", "fw-ship-s6-title", "fw-ship-s6-body"),
];

pub(crate) const SHIP_TRY_PROMPT: &str = "Use the vmux-ship skill to draft a visual ECS spec (starting with plain-language User Impact) for a new feature and trace all 6 stages from spec to merge.";

fn next_tab_index(current: usize, total: usize, key: &Key) -> Option<usize> {
    if total == 0 {
        return None;
    }
    match key {
        Key::ArrowRight => Some((current + 1) % total),
        Key::ArrowLeft => Some((current + total - 1) % total),
        Key::Home => Some(0),
        Key::End => Some(total - 1),
        _ => None,
    }
}

#[component]
pub fn ArchitectureDepthSwitcher() -> Element {
    let mut active = use_signal(|| 0usize);
    let current = active().min(DEPTH_LEVELS.len().saturating_sub(1));

    rsx! {
        div {
            class: "mt-7",
            "data-arch-depth-switcher": "",
            div {
                role: "tablist",
                aria_label: "{t(\"fw-depth-label\")}",
                class: "flex items-center gap-x-6 overflow-x-auto border-b border-border",
                for (idx, (id, badge, tab_key)) in DEPTH_LEVELS.iter().enumerate() {
                    button {
                        key: "{id}",
                        id: "arch-depth-tab-{id}",
                        r#type: "button",
                        role: "tab",
                        aria_selected: if idx == current { "true" } else { "false" },
                        aria_controls: "arch-depth-panel-{id}",
                        tabindex: if idx == current { "0" } else { "-1" },
                        "data-depth-tab": "{id}",
                        class: if idx == current {
                            "-mb-px relative inline-flex shrink-0 cursor-pointer items-baseline gap-2 border-b-2 border-text pb-3 pt-1 text-left text-[13px] font-medium text-text transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                        } else {
                            "-mb-px relative inline-flex shrink-0 cursor-pointer items-baseline gap-2 border-b-2 border-transparent pb-3 pt-1 text-left text-[13px] font-medium text-text-muted transition-colors hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                        },
                        onclick: move |_| active.set(idx),
                        onkeydown: move |evt| {
                            if let Some(next) = next_tab_index(idx, DEPTH_LEVELS.len(), &evt.key()) {
                                active.set(next);
                            }
                        },
                        span {
                            class: if idx == current {
                                "font-mono text-[11px] tabular-nums text-text-muted"
                            } else {
                                "font-mono text-[11px] tabular-nums text-text-faint"
                            },
                            "{badge}"
                        }
                        span { "{t(tab_key)}" }
                    }
                }
            }

            div {
                id: "arch-depth-panel-l1",
                role: "tabpanel",
                aria_labelledby: "arch-depth-tab-l1",
                "data-depth-panel": "l1",
                class: if current == 0 {
                    "animate-panel-reveal pt-8 pb-2"
                } else {
                    "hidden"
                },
                DepthLevelOne {}
            }

            div {
                id: "arch-depth-panel-l2",
                role: "tabpanel",
                aria_labelledby: "arch-depth-tab-l2",
                "data-depth-panel": "l2",
                class: if current == 1 {
                    "animate-panel-reveal pt-8 pb-2"
                } else {
                    "hidden"
                },
                DepthLevelTwo {}
            }

            div {
                id: "arch-depth-panel-l3",
                role: "tabpanel",
                aria_labelledby: "arch-depth-tab-l3",
                "data-depth-panel": "l3",
                class: if current == 2 {
                    "animate-panel-reveal pt-8 pb-2"
                } else {
                    "hidden"
                },
                DepthLevelThree {}
            }

            div {
                id: "arch-depth-panel-l4",
                role: "tabpanel",
                aria_labelledby: "arch-depth-tab-l4",
                "data-depth-panel": "l4",
                class: if current == 3 {
                    "animate-panel-reveal pt-8 pb-2"
                } else {
                    "hidden"
                },
                DepthLevelFour {}
            }
        }
    }
}

#[component]
fn DepthPanelHeader(
    audience_key: &'static str,
    title_key: &'static str,
    lead_key: &'static str,
) -> Element {
    rsx! {
        p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
            "{t(audience_key)}"
        }
        h3 { class: "mt-2 text-lg font-semibold tracking-[-0.02em] text-text sm:text-xl",
            InlineText { text: t(title_key).to_string() }
        }
        p { class: "mt-2.5 max-w-3xl text-sm leading-relaxed text-text-muted",
            InlineText { text: t(lead_key).to_string() }
        }
    }
}

#[component]
fn DepthLevelOne() -> Element {
    rsx! {
        DepthPanelHeader {
            audience_key: "fw-depth-l1-audience",
            title_key: "fw-depth-l1-title",
            lead_key: "fw-depth-l1-lead",
        }
        div { class: "mt-8 grid gap-x-8 gap-y-6 sm:grid-cols-3",
            for (step, title_key, body_key) in [
                ("01", "fw-depth-l1-box1-title", "fw-depth-l1-box1-body"),
                ("02", "fw-depth-l1-box2-title", "fw-depth-l1-box2-body"),
                ("03", "fw-depth-l1-box3-title", "fw-depth-l1-box3-body"),
            ] {
                div {
                    key: "{title_key}",
                    class: "border-t border-border pt-4",
                    p { class: "font-mono text-[11px] tabular-nums text-text-faint", "{step}" }
                    p { class: "mt-2 text-sm font-medium text-text",
                        InlineText { text: t(title_key).to_string() }
                    }
                    p { class: "mt-1.5 text-[13px] leading-relaxed text-text-muted",
                        InlineText { text: t(body_key).to_string() }
                    }
                }
            }
        }
        div { class: "mt-8 flex flex-wrap items-center justify-between gap-4 border-t border-border pt-5",
            p { class: "text-xs leading-relaxed text-text-muted sm:text-sm",
                InlineText { text: t("fw-depth-l1-ship-note").to_string() }
            }
            a {
                class: "group inline-flex shrink-0 items-center gap-1.5 text-xs font-medium text-text no-underline transition-colors hover:text-text-muted sm:text-sm",
                href: "#ship-workflow",
                span { "{t(\"fw-depth-l1-ship-cta\")}" }
                span { class: "transition-transform duration-150 group-hover:translate-x-0.5", "→" }
            }
        }
    }
}

#[component]
fn DepthLevelTwo() -> Element {
    rsx! {
        DepthPanelHeader {
            audience_key: "fw-depth-l2-audience",
            title_key: "fw-depth-l2-title",
            lead_key: "fw-depth-l2-lead",
        }
        div { class: "mt-8 grid items-center gap-6 border-t border-border pt-6 pb-2 sm:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)]",
            div {
                p { class: "text-sm font-medium text-text",
                    "{t(\"fw-depth-l2-flow-host-title\")}"
                }
                p { class: "mt-1 text-[13px] leading-relaxed text-text-muted",
                    "{t(\"fw-depth-l2-flow-host-body\")}"
                }
            }
            div { class: "flex flex-row items-center justify-center gap-5 border-y border-border/70 py-2.5 sm:flex-col sm:gap-2 sm:border-x sm:border-y-0 sm:px-6 sm:py-1",
                span { class: "font-mono text-xs font-medium text-text",
                    "{t(\"fw-depth-l2-flow-down\")}"
                }
                span { class: "font-mono text-xs font-medium text-text-muted",
                    "{t(\"fw-depth-l2-flow-up\")}"
                }
            }
            div {
                p { class: "text-sm font-medium text-text",
                    "{t(\"fw-depth-l2-flow-ui-title\")}"
                }
                p { class: "mt-1 text-[13px] leading-relaxed text-text-muted",
                    "{t(\"fw-depth-l2-flow-ui-body\")}"
                }
            }
        }
        div { class: "mt-6 grid gap-x-8 gap-y-6 sm:grid-cols-3",
            for (title_key, body_key) in [
                ("fw-depth-l2-p1-title", "fw-depth-l2-p1-body"),
                ("fw-depth-l2-p2-title", "fw-depth-l2-p2-body"),
                ("fw-depth-l2-p3-title", "fw-depth-l2-p3-body"),
            ] {
                div {
                    key: "{title_key}",
                    class: "border-t border-border pt-4",
                    p { class: "text-sm font-medium text-text",
                        InlineText { text: t(title_key).to_string() }
                    }
                    p { class: "mt-1.5 text-[13px] leading-relaxed text-text-muted",
                        InlineText { text: t(body_key).to_string() }
                    }
                }
            }
        }
    }
}

#[component]
fn DepthLevelThree() -> Element {
    rsx! {
        DepthPanelHeader {
            audience_key: "fw-depth-l3-audience",
            title_key: "fw-depth-l3-title",
            lead_key: "fw-depth-l3-lead",
        }
        div { class: "mt-8 overflow-x-auto border-t border-border pt-6",
            ArchitectureDiagram {}
        }
        div { class: "mt-8 border-t border-border pt-6",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                "{t(\"fw-depth-l3-dag-title\")}"
            }
            div { class: "mt-4 grid gap-x-8 gap-y-5 sm:grid-cols-3",
                for (layer, desc_key) in [
                    ("crates/sdk/*", "fw-depth-l3-dag-sdk"),
                    ("crates/product/*", "fw-depth-l3-dag-product"),
                    ("crates/product/app/*", "fw-depth-l3-dag-app"),
                ] {
                    div {
                        key: "{layer}",
                        code { class: "font-mono text-xs font-semibold text-text", "{layer}" }
                        p { class: "mt-1.5 text-[13px] leading-relaxed text-text-muted",
                            InlineText { text: t(desc_key).to_string() }
                        }
                    }
                }
            }
        }
        div { class: "mt-8 grid gap-x-8 gap-y-6 sm:grid-cols-2",
            for (title_key, body_key) in [
                ("fw-depth-l3-p1-title", "fw-depth-l3-p1-body"),
                ("fw-depth-l3-p2-title", "fw-depth-l3-p2-body"),
            ] {
                div {
                    key: "{title_key}",
                    class: "border-t border-border pt-4",
                    p { class: "text-sm font-medium text-text",
                        InlineText { text: t(title_key).to_string() }
                    }
                    p { class: "mt-1.5 text-[13px] leading-relaxed text-text-muted",
                        InlineText { text: t(body_key).to_string() }
                    }
                }
            }
        }
    }
}

#[component]
fn DepthLevelFour() -> Element {
    rsx! {
        DepthPanelHeader {
            audience_key: "fw-depth-l4-audience",
            title_key: "fw-depth-l4-title",
            lead_key: "fw-depth-l4-lead",
        }
        div { class: "mt-8 grid gap-x-8 gap-y-6 sm:grid-cols-2",
            for (title_key, body_key) in [
                ("fw-depth-l4-g1-title", "fw-depth-l4-g1-body"),
                ("fw-depth-l4-g2-title", "fw-depth-l4-g2-body"),
                ("fw-depth-l4-g3-title", "fw-depth-l4-g3-body"),
                ("fw-depth-l4-g4-title", "fw-depth-l4-g4-body"),
            ] {
                div {
                    key: "{title_key}",
                    class: "border-t border-border pt-4",
                    p { class: "font-mono text-xs font-semibold text-text",
                        "{t(title_key)}"
                    }
                    p { class: "mt-1.5 text-[13px] leading-relaxed text-text-muted",
                        InlineText { text: t(body_key).to_string() }
                    }
                }
            }
        }
        div { class: "mt-8 flex justify-end border-t border-border pt-5",
            a {
                class: "group inline-flex items-center gap-1.5 text-xs font-medium text-text no-underline transition-colors hover:text-text-muted sm:text-sm",
                href: "#ship-workflow",
                span { "{t(\"fw-depth-l4-ship-cta\")}" }
                span { class: "transition-transform duration-150 group-hover:translate-x-0.5", "→" }
            }
        }
    }
}

#[component]
pub fn ShipWorkflowDiagram() -> Element {
    let deep_link = run_prompt_deep_link(SHIP_TRY_PROMPT);

    rsx! {
        div {
            class: "mt-7",
            "data-ship-workflow-diagram": "",
            div {
                p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                    "{t(\"fw-ship-stages-label\")}"
                }
                ol { class: "mt-4 grid list-none gap-x-8 gap-y-6 p-0 sm:grid-cols-2 lg:grid-cols-3",
                    for (num, title_key, body_key) in SHIP_STAGES.iter() {
                        li {
                            key: "{title_key}",
                            "data-ship-stage": "{num}",
                            class: "border-t border-border pt-4",
                            div { class: "flex items-baseline gap-2",
                                span { class: "font-mono text-[11px] tabular-nums text-text-faint",
                                    "{num}"
                                }
                                p { class: "text-sm font-medium text-text",
                                    InlineText { text: t(title_key).to_string() }
                                }
                            }
                            p { class: "mt-1.5 text-[13px] leading-relaxed text-text-muted",
                                InlineText { text: t(body_key).to_string() }
                            }
                        }
                    }
                }
            }

            div { class: "mt-10",
                p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                    "{t(\"fw-ship-ex-kicker\")}"
                }
                div { class: "mt-4 grid gap-x-8 gap-y-6 sm:grid-cols-3",
                    for (label_key, body_key) in [
                        ("fw-ship-ex-step1-label", "fw-ship-ex-step1-body"),
                        ("fw-ship-ex-step2-label", "fw-ship-ex-step2-body"),
                        ("fw-ship-ex-step3-label", "fw-ship-ex-step3-body"),
                    ] {
                        div {
                            key: "{label_key}",
                            class: "border-t border-border pt-4",
                            p { class: "font-mono text-xs font-medium text-text",
                                "{t(label_key)}"
                            }
                            p { class: "mt-1.5 text-[13px] leading-relaxed text-text-muted",
                                InlineText { text: t(body_key).to_string() }
                            }
                        }
                    }
                }
            }

            div { class: "mt-8 flex flex-wrap items-center justify-between gap-4 border-t border-border pt-5",
                p { class: "text-xs leading-relaxed text-text-muted sm:text-sm",
                    InlineText { text: t("fw-ship-try-label").to_string() }
                }
                a {
                    class: "group inline-flex shrink-0 items-center gap-1.5 text-xs font-medium text-text no-underline transition-colors hover:text-text-muted sm:text-sm",
                    href: "{deep_link}",
                    span { "{t(\"uc-try-in-vmux\")}" }
                    span { class: "transition-transform duration-150 group-hover:translate-x-0.5", "→" }
                }
            }
        }
    }
}
