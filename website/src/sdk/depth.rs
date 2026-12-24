use dioxus::prelude::*;

use crate::i18n::t;
use crate::mdx::render::InlineText;
use crate::site::{SectionAnchorButton, run_prompt_deep_link};

use super::sections::ArchitectureDiagram;

const ARCH_SECTIONS: &[(&str, &str)] = &[
    ("arch-overview", "fw-depth-l1-tab"),
    ("arch-app-dev", "fw-depth-l2-tab"),
    ("arch-ecs-crates", "fw-depth-l3-tab"),
    ("arch-specs-checks", "fw-depth-l4-tab"),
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

#[component]
pub fn ArchitectureGuide() -> Element {
    rsx! {
        div {
            class: "mt-7",
            "data-arch-guide": "",
            nav {
                aria_label: "{t(\"fw-depth-label\")}",
                "data-arch-toc": "",
                class: "flex flex-wrap items-baseline gap-x-3 gap-y-1.5 border-y border-border/70 py-3 text-xs sm:text-[13px]",
                span { class: "font-medium text-text-faint", "{t(\"fw-arch-toc-label\")}:" }
                for (idx, (id, label_key)) in ARCH_SECTIONS.iter().enumerate() {
                    span {
                        key: "{id}",
                        class: "inline-flex items-baseline gap-3",
                        if idx > 0 {
                            span { class: "select-none text-text-faint/60", "·" }
                        }
                        a {
                            href: "#{id}",
                            class: "text-text-muted underline decoration-border-strong underline-offset-4 transition-colors hover:text-text hover:decoration-text",
                            "{t(label_key)}"
                        }
                    }
                }
            }

            ArchOverviewSection {}
            ArchAppDevSection {}
            ArchEcsCratesSection {}
            ArchSpecsChecksSection {}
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
            h4 { class: "text-sm font-semibold text-text",
                "{t(\"fw-ship-stages-label\")}"
            }
            ol { class: "mt-4 max-w-3xl list-none divide-y divide-border/70 border-y border-border/70 p-0",
                for (idx, (num, title_key, body_key)) in SHIP_STAGES.iter().enumerate() {
                    li {
                        key: "{title_key}",
                        "data-ship-stage": "{num}",
                        class: "flex items-baseline gap-3.5 py-3.5",
                        span { class: "w-5 shrink-0 font-mono text-xs tabular-nums text-text-faint",
                            "{idx + 1}."
                        }
                        div { class: "min-w-0 flex-1",
                            p { class: "text-sm font-semibold text-text",
                                InlineText { text: t(title_key).to_string() }
                            }
                            p { class: "mt-1 text-sm leading-relaxed text-text-muted",
                                InlineText { text: t(body_key).to_string() }
                            }
                        }
                    }
                }
            }

            h4 { class: "mt-8 text-sm font-semibold text-text",
                "{t(\"fw-ship-ex-kicker\")}"
            }
            dl { class: "mt-4 max-w-3xl space-y-4 border-l-2 border-border pl-4",
                for (label_key, body_key) in [
                    ("fw-ship-ex-step1-label", "fw-ship-ex-step1-body"),
                    ("fw-ship-ex-step2-label", "fw-ship-ex-step2-body"),
                    ("fw-ship-ex-step3-label", "fw-ship-ex-step3-body"),
                ] {
                    div { key: "{label_key}",
                        dt { class: "text-sm font-semibold text-text",
                            "{t(label_key)}"
                        }
                        dd { class: "mt-1 text-sm leading-relaxed text-text-muted",
                            InlineText { text: t(body_key).to_string() }
                        }
                    }
                }
            }

            div { class: "mt-7 flex max-w-3xl flex-wrap items-center justify-between gap-3 border-t border-border pt-4",
                p { class: "text-sm leading-relaxed text-text-muted",
                    InlineText { text: t("fw-ship-try-label").to_string() }
                }
                a {
                    class: "group inline-flex shrink-0 items-center gap-1 text-sm font-medium text-link underline decoration-link/40 underline-offset-2 transition-colors hover:text-link-hover",
                    href: "{deep_link}",
                    span { "{t(\"uc-try-in-vmux\")}" }
                    span { class: "transition-transform duration-150 group-hover:translate-x-0.5", "→" }
                }
            }
        }
    }
}

#[component]
fn ArchSectionHeading(
    id: &'static str,
    title_key: &'static str,
    lead_key: &'static str,
) -> Element {
    rsx! {
        h3 { class: "group/heading flex items-center gap-1.5 text-lg font-semibold tracking-[-0.02em] text-text sm:text-xl",
            span { InlineText { text: t(title_key).to_string() } }
            SectionAnchorButton { id: id.to_string() }
        }
        p { class: "mt-2.5 max-w-3xl text-sm leading-relaxed text-text-muted",
            InlineText { text: t(lead_key).to_string() }
        }
    }
}

#[component]
fn ArchDefinitionList(items: Vec<(&'static str, &'static str)>) -> Element {
    rsx! {
        dl { class: "mt-5 max-w-3xl space-y-4 border-l-2 border-border pl-4",
            for (title_key, body_key) in items {
                div { key: "{title_key}",
                    dt { class: "text-sm font-semibold text-text",
                        InlineText { text: t(title_key).to_string() }
                    }
                    dd { class: "mt-1 text-sm leading-relaxed text-text-muted",
                        InlineText { text: t(body_key).to_string() }
                    }
                }
            }
        }
    }
}

#[component]
fn ArchOverviewSection() -> Element {
    rsx! {
        section {
            id: "arch-overview",
            "data-arch-section": "overview",
            class: "scroll-mt-24 pt-9",
            ArchSectionHeading {
                id: "arch-overview",
                title_key: "fw-depth-l1-title",
                lead_key: "fw-depth-l1-lead",
            }
            div { class: "mt-6 overflow-x-auto rounded-xl border border-border bg-surface/50 p-4 sm:p-5",
                ArchitectureDiagram {}
            }
            ArchDefinitionList {
                items: vec![
                    ("fw-depth-l1-box1-title", "fw-depth-l1-box1-body"),
                    ("fw-depth-l1-box2-title", "fw-depth-l1-box2-body"),
                    ("fw-depth-l1-box3-title", "fw-depth-l1-box3-body"),
                ],
            }
            p { class: "mt-5 max-w-3xl text-sm leading-relaxed text-text-muted",
                InlineText { text: t("fw-depth-l1-ship-note").to_string() }
                " "
                a {
                    class: "inline-flex items-center gap-1 font-medium text-link underline decoration-link/40 underline-offset-2 transition-colors hover:text-link-hover",
                    href: "#ship-workflow",
                    "{t(\"fw-depth-l1-ship-cta\")} →"
                }
            }
        }
    }
}

#[component]
fn ArchAppDevSection() -> Element {
    rsx! {
        section {
            id: "arch-app-dev",
            "data-arch-section": "app-dev",
            class: "mt-10 scroll-mt-24 border-t border-border pt-9",
            ArchSectionHeading {
                id: "arch-app-dev",
                title_key: "fw-depth-l2-title",
                lead_key: "fw-depth-l2-lead",
            }
            div { class: "mt-5 max-w-3xl rounded-xl border border-border bg-surface/50 px-4 py-3.5",
                div {
                    p { class: "text-sm font-semibold text-text",
                        "{t(\"fw-depth-l2-flow-host-title\")}"
                    }
                    p { class: "mt-0.5 text-sm leading-relaxed text-text-muted",
                        "{t(\"fw-depth-l2-flow-host-body\")}"
                    }
                }
                div { class: "my-3 flex flex-wrap items-center gap-x-5 gap-y-1 border-y border-border/70 py-2 font-mono text-xs",
                    span { class: "font-medium text-text",
                        "{t(\"fw-depth-l2-flow-down\")}"
                    }
                    span { class: "font-medium text-text-muted",
                        "{t(\"fw-depth-l2-flow-up\")}"
                    }
                }
                div {
                    p { class: "text-sm font-semibold text-text",
                        "{t(\"fw-depth-l2-flow-ui-title\")}"
                    }
                    p { class: "mt-0.5 text-sm leading-relaxed text-text-muted",
                        "{t(\"fw-depth-l2-flow-ui-body\")}"
                    }
                }
            }
            ArchDefinitionList {
                items: vec![
                    ("fw-depth-l2-p1-title", "fw-depth-l2-p1-body"),
                    ("fw-depth-l2-p2-title", "fw-depth-l2-p2-body"),
                    ("fw-depth-l2-p3-title", "fw-depth-l2-p3-body"),
                ],
            }
        }
    }
}

#[component]
fn ArchEcsCratesSection() -> Element {
    rsx! {
        section {
            id: "arch-ecs-crates",
            "data-arch-section": "ecs-crates",
            class: "mt-10 scroll-mt-24 border-t border-border pt-9",
            ArchSectionHeading {
                id: "arch-ecs-crates",
                title_key: "fw-depth-l3-title",
                lead_key: "fw-depth-l3-lead",
            }
            h4 { class: "mt-6 text-sm font-semibold text-text",
                "{t(\"fw-depth-l3-dag-title\")}"
            }
            div { class: "mt-3 overflow-x-auto rounded-xl border border-border",
                table { class: "w-full border-collapse text-left text-xs sm:text-sm",
                    thead { class: "border-b border-border bg-surface/70 font-mono text-[11px] uppercase tracking-[0.08em] text-text-faint",
                        tr {
                            th { class: "px-4 py-2.5 font-medium", "{t(\"fw-arch-col-layer\")}" }
                            th { class: "px-4 py-2.5 font-medium", "{t(\"fw-arch-col-role\")}" }
                        }
                    }
                    tbody { class: "divide-y divide-border",
                        for (layer, desc_key) in [
                            ("crates/sdk/*", "fw-depth-l3-dag-sdk"),
                            ("crates/product/*", "fw-depth-l3-dag-product"),
                            ("crates/product/app/*", "fw-depth-l3-dag-app"),
                        ] {
                            tr { key: "{layer}", class: "bg-bg/40",
                                td { class: "whitespace-nowrap px-4 py-2.5 font-mono text-xs font-medium text-text",
                                    "{layer}"
                                }
                                td { class: "px-4 py-2.5 text-xs leading-relaxed text-text-muted sm:text-sm",
                                    InlineText { text: t(desc_key).to_string() }
                                }
                            }
                        }
                    }
                }
            }
            ArchDefinitionList {
                items: vec![
                    ("fw-depth-l3-p1-title", "fw-depth-l3-p1-body"),
                    ("fw-depth-l3-p2-title", "fw-depth-l3-p2-body"),
                ],
            }
        }
    }
}

#[component]
fn ArchSpecsChecksSection() -> Element {
    rsx! {
        section {
            id: "arch-specs-checks",
            "data-arch-section": "specs-checks",
            class: "mt-10 scroll-mt-24 border-t border-border pt-9",
            ArchSectionHeading {
                id: "arch-specs-checks",
                title_key: "fw-depth-l4-title",
                lead_key: "fw-depth-l4-lead",
            }
            dl { class: "mt-5 max-w-3xl divide-y divide-border/70 border-y border-border/70",
                for (title_key, body_key) in [
                    ("fw-depth-l4-g1-title", "fw-depth-l4-g1-body"),
                    ("fw-depth-l4-g2-title", "fw-depth-l4-g2-body"),
                    ("fw-depth-l4-g3-title", "fw-depth-l4-g3-body"),
                    ("fw-depth-l4-g4-title", "fw-depth-l4-g4-body"),
                ] {
                    div {
                        key: "{title_key}",
                        class: "grid gap-x-4 gap-y-1 py-3 sm:grid-cols-[9rem_minmax(0,1fr)] sm:items-baseline",
                        dt { class: "font-mono text-xs font-semibold text-text",
                            "{t(title_key)}"
                        }
                        dd { class: "text-sm leading-relaxed text-text-muted",
                            InlineText { text: t(body_key).to_string() }
                        }
                    }
                }
            }
            p { class: "mt-5 max-w-3xl text-sm",
                a {
                    class: "inline-flex items-center gap-1 font-medium text-link underline decoration-link/40 underline-offset-2 transition-colors hover:text-link-hover",
                    href: "#ship-workflow",
                    "{t(\"fw-depth-l4-ship-cta\")} →"
                }
            }
        }
    }
}
