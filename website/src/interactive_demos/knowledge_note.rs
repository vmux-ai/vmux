use dioxus::prelude::*;

use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KnowledgeTab {
    Note,
    Kanban,
    Diff,
}

#[derive(Clone, PartialEq, Eq)]
struct KanbanCard {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    tag: &'static str,
    column: usize,
}

const COLUMNS: &[&str] = &["Research", "Shortlist", "Booked"];

fn initial_cards() -> Vec<KanbanCard> {
    vec![
        KanbanCard {
            id: "flights",
            title: "Lisbon Weekend Flights",
            subtitle: "TAP €238 · 10kg cabin bag included",
            tag: "#flights",
            column: 1,
        },
        KanbanCard {
            id: "hotel",
            title: "Baixa / Alfama Stay",
            subtitle: "Walkable to Tram 28 & Rossio",
            tag: "#hotel",
            column: 0,
        },
        KanbanCard {
            id: "cafe",
            title: "Time Out & Pastéis Map",
            subtitle: "3 pinned stops · OpenStreetMap coords",
            tag: "#map",
            column: 2,
        },
    ]
}

#[component]
pub fn KnowledgeNoteDemo(initial_tab: KnowledgeTab) -> Element {
    let mut tab = use_signal(move || initial_tab);
    let mut cards = use_signal(initial_cards);

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-1.5",
                span { class: "truncate font-mono text-[11px] text-text-muted",
                    "vmux://knowledge/projects/lisbon-weekend.md"
                }
                div { class: "flex items-center gap-1",
                    for (target, label_key) in [
                        (KnowledgeTab::Note, "demo-kb-note"),
                        (KnowledgeTab::Kanban, "demo-kb-kanban"),
                        (KnowledgeTab::Diff, "demo-kb-diff"),
                    ] {
                        button {
                            r#type: "button",
                            class: if tab() == target {
                                "cursor-pointer rounded-md bg-text px-2.5 py-1 text-[11px] font-medium text-bg"
                            } else {
                                "cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium text-text-muted hover:bg-bg hover:text-text"
                            },
                            onclick: move |_| tab.set(target),
                            "{t(label_key)}"
                        }
                    }
                }
            }

            match tab() {
                KnowledgeTab::Note => rsx! {
                    div { class: "flex flex-1 flex-col gap-3 rounded-xl border border-border bg-surface/30 p-3.5 text-xs",
                        div { class: "flex flex-wrap items-center gap-1.5 rounded-lg border border-border bg-bg px-3 py-2",
                            span { class: "font-mono text-[10px] uppercase tracking-wider text-text-faint", "Properties" }
                            span { class: "rounded-full border border-border bg-surface px-2 py-0.5 font-mono text-[10px] text-text", "status: Shortlist" }
                            span { class: "rounded-full border border-border bg-surface px-2 py-0.5 font-mono text-[10px] text-text-muted", "#travel" }
                            span { class: "rounded-full border border-border bg-surface px-2 py-0.5 font-mono text-[10px] text-text-muted", "#lisbon" }
                        }

                        div { class: "grid gap-3 sm:grid-cols-2",
                            div { class: "rounded-lg border border-border bg-bg p-3",
                                p { class: "font-mono text-[10px] uppercase tracking-wider text-text-faint", "```chart · Fare comparison (EUR)" }
                                div { class: "mt-2 space-y-2",
                                    for (label, eur, width_cls) in [
                                        ("TAP Air Portugal", "€238", "w-[74%]"),
                                        ("Transavia (+bag)", "€254", "w-[82%]"),
                                        ("Air France", "€259", "w-[88%]"),
                                    ] {
                                        div { class: "space-y-0.5",
                                            div { class: "flex justify-between text-[11px]",
                                                span { class: "text-text", "{label}" }
                                                span { class: "font-mono text-text-muted", "{eur}" }
                                            }
                                            div { class: "h-1.5 w-full overflow-hidden rounded-full bg-surface",
                                                div { class: "h-full rounded-full bg-text/75 {width_cls}" }
                                            }
                                        }
                                    }
                                }
                            }
                            div { class: "rounded-lg border border-border bg-bg p-3",
                                p { class: "font-mono text-[10px] uppercase tracking-wider text-text-faint", "```map · Weekend Stops" }
                                ul { class: "mt-2 space-y-1.5 text-[11px]",
                                    li { class: "flex items-center justify-between gap-2",
                                        span { class: "font-medium text-text", "Day 1 · Baixa-Chiado" }
                                        span { class: "font-mono text-[10px] text-text-faint", "38.7107, -9.1390" }
                                    }
                                    li { class: "flex items-center justify-between gap-2",
                                        span { class: "font-medium text-text", "Day 1 · Alfama & Tram 28" }
                                        span { class: "font-mono text-[10px] text-text-faint", "38.7117, -9.1303" }
                                    }
                                    li { class: "flex items-center justify-between gap-2",
                                        span { class: "font-medium text-text", "Day 2 · Belém Tower" }
                                        span { class: "font-mono text-[10px] text-text-faint", "38.6916, -9.2160" }
                                    }
                                }
                            }
                        }
                    }
                },
                KnowledgeTab::Kanban => rsx! {
                    div { class: "grid flex-1 gap-2.5 sm:grid-cols-3",
                        for (col_idx, col_name) in COLUMNS.iter().enumerate() {
                            {
                                let col_cards: Vec<KanbanCard> = cards
                                    .read()
                                    .iter()
                                    .filter(|c| c.column == col_idx)
                                    .cloned()
                                    .collect();
                                rsx! {
                                    section {
                                        key: "{col_name}",
                                        class: "flex flex-col rounded-xl border border-border bg-surface/50",
                                        header { class: "flex items-center justify-between border-b border-border px-3 py-2",
                                            h3 { class: "text-xs font-semibold text-text", "{col_name}" }
                                            span { class: "rounded-full border border-border bg-bg px-1.5 py-0.25 font-mono text-[10px] text-text-muted",
                                                "{col_cards.len()}"
                                            }
                                        }
                                        div { class: "flex flex-1 flex-col gap-2 p-2",
                                            for card in col_cards {
                                                {
                                                    let card_id = card.id;
                                                    rsx! {
                                                        div {
                                                            key: "{card.id}",
                                                            class: "flex flex-col gap-1.5 rounded-lg border border-border bg-bg p-2.5",
                                                            p { class: "text-xs font-medium text-text", "{card.title}" }
                                                            p { class: "text-[11px] text-text-muted", "{card.subtitle}" }
                                                            div { class: "flex items-center justify-between pt-1",
                                                                span { class: "rounded-full border border-border bg-surface px-1.5 py-0.25 font-mono text-[10px] text-text-faint",
                                                                    "{card.tag}"
                                                                }
                                                                div { class: "flex items-center gap-1",
                                                                    if col_idx > 0 {
                                                                        button {
                                                                            r#type: "button",
                                                                            class: "cursor-pointer rounded border border-border px-1.5 py-0.5 text-[10px] text-text-muted hover:bg-surface hover:text-text",
                                                                            aria_label: "Move left",
                                                                            onclick: move |_| {
                                                                                if let Some(item) = cards.write().iter_mut().find(|c| c.id == card_id) {
                                                                                    item.column = item.column.saturating_sub(1);
                                                                                }
                                                                            },
                                                                            "←"
                                                                        }
                                                                    }
                                                                    if col_idx + 1 < COLUMNS.len() {
                                                                        button {
                                                                            r#type: "button",
                                                                            class: "cursor-pointer rounded border border-border px-1.5 py-0.5 text-[10px] text-text-muted hover:bg-surface hover:text-text",
                                                                            aria_label: "Move right",
                                                                            onclick: move |_| {
                                                                                if let Some(item) = cards.write().iter_mut().find(|c| c.id == card_id) {
                                                                                    item.column = (item.column + 1).min(COLUMNS.len() - 1);
                                                                                }
                                                                            },
                                                                            "→"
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
                },
                KnowledgeTab::Diff => rsx! {
                    div { class: "flex flex-1 flex-col gap-2 rounded-xl border border-border bg-code-bg p-3.5 font-mono text-[11px] leading-relaxed",
                        div { class: "text-text-faint", "patch_knowledge · projects/lisbon-weekend.md (live agent update)" }
                        div { class: "text-text-muted", "  ## Flight Shortlist" }
                        div { class: "text-rose-600 dark:text-rose-400", "- | TAP Air Portugal | ORY 18:45 | 252 EUR |" }
                        div { class: "text-emerald-600 dark:text-emerald-400", "+ | TAP Air Portugal | ORY 18:45 | 238 EUR (10 kg included) |" }
                        div { class: "text-emerald-600 dark:text-emerald-400", "+ - Source: https://www.flytap.com/ (checked 2m ago)" }
                    }
                },
            }
        }
    }
}
