use dioxus::prelude::*;

use crate::i18n::t;

const CARDS: &[(&str, &str, &str)] = &[
    (
        "Why does Vmux separate Host ECS from Dioxus UI?",
        "So every target (Desktop, Web, TUI, Mobile, Service) shares one pure-data Bevy ECS core via typed UiState snapshots and UiEvent intents.",
        "p. 4 · Architecture §2.1",
    ),
    (
        "How do /transcript links jump inside a study note?",
        "Each bullet stores a clickable [MM:SS](url#t=seconds) anchor that seeks the neighboring Chromium video pane directly to that moment.",
        "04:18 · Lecture Timestamp",
    ),
];

#[component]
pub fn StudyPdfDemo() -> Element {
    let mut card_idx = use_signal(|| 0usize);
    let mut revealed = use_signal(|| false);
    let mut active_ts = use_signal(|| "04:18");
    let mut score = use_signal(|| (1usize, 0usize));

    let (question, answer, citation) = CARDS[card_idx() % CARDS.len()];
    let (mastered, review) = score();

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-2 text-xs",
                div { class: "flex items-center gap-2",
                    span { class: "font-mono text-[11px] font-medium text-text", "vmux://pdf/ · /quiz" }
                    span { class: "rounded-full border border-border bg-bg px-2 py-0.5 font-mono text-[10px] text-text-muted",
                        "{citation}"
                    }
                }
                span { class: "font-mono text-[10px] text-text-muted",
                    "Mastered: {mastered} · Review: {review}"
                }
            }

            div { class: "flex flex-wrap items-center gap-1.5",
                for (ts, label) in [
                    ("02:05", "Intro & ECS Core"),
                    ("04:18", "UiState / UiEvent Bridge"),
                    ("09:42", "Driver Isolation"),
                ] {
                    button {
                        r#type: "button",
                        class: if active_ts() == ts {
                            "cursor-pointer rounded-full bg-text px-2.5 py-0.5 font-mono text-[10px] font-medium text-bg"
                        } else {
                            "cursor-pointer rounded-full border border-border bg-surface px-2.5 py-0.5 font-mono text-[10px] text-text-muted hover:text-text"
                        },
                        onclick: move |_| active_ts.set(ts),
                        "[{ts}] {label}"
                    }
                }
            }

            div { class: "flex flex-1 flex-col justify-between gap-3 rounded-xl border border-border-strong bg-surface/40 p-4",
                div {
                    p { class: "font-mono text-[10px] uppercase tracking-[0.08em] text-text-faint",
                        "Active Recall · Card {(card_idx() % CARDS.len()) + 1}/{CARDS.len()}"
                    }
                    p { class: "mt-1.5 text-sm font-medium text-text", "{question}" }
                    if revealed() {
                        p { class: "mt-2 rounded-lg border border-border bg-bg p-3 text-xs leading-relaxed text-text-muted",
                            "{answer}"
                        }
                    }
                }

                div { class: "flex flex-wrap items-center gap-2",
                    if !revealed() {
                        button {
                            r#type: "button",
                            class: "cursor-pointer rounded-lg bg-text px-3 py-1.5 text-xs font-medium text-bg hover:opacity-90",
                            onclick: move |_| revealed.set(true),
                            "Reveal Answer"
                        }
                    } else {
                        button {
                            r#type: "button",
                            class: "cursor-pointer rounded-lg bg-text px-3 py-1.5 text-xs font-medium text-bg hover:opacity-90",
                            onclick: move |_| {
                                score.set((mastered + 1, review));
                                card_idx.set((card_idx() + 1) % CARDS.len());
                                revealed.set(false);
                            },
                            "Got it →"
                        }
                        button {
                            r#type: "button",
                            class: "cursor-pointer rounded-lg border border-border bg-bg px-3 py-1.5 text-xs font-medium text-text-muted hover:text-text",
                            onclick: move |_| {
                                score.set((mastered, review + 1));
                                card_idx.set((card_idx() + 1) % CARDS.len());
                                revealed.set(false);
                            },
                            "{t(\"demo-interactive-reset\")}"
                        }
                    }
                }
            }
        }
    }
}
