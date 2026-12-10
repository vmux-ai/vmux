use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;

use super::ecs_bridge::use_ecs_host;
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

#[derive(Resource, Clone, PartialEq, Eq)]
struct StudyUiState {
    card_idx: usize,
    revealed: bool,
    active_ts: &'static str,
    mastered: usize,
    review: usize,
}

#[derive(Message, Clone, Copy)]
enum StudyUiEvent {
    SelectTimestamp(&'static str),
    Reveal,
    Grade { mastered: bool },
}

fn handle_study(mut events: MessageReader<StudyUiEvent>, mut state: ResMut<StudyUiState>) {
    for event in events.read() {
        match *event {
            StudyUiEvent::SelectTimestamp(ts) => state.active_ts = ts,
            StudyUiEvent::Reveal => state.revealed = true,
            StudyUiEvent::Grade { mastered } => {
                if mastered {
                    state.mastered += 1;
                } else {
                    state.review += 1;
                }
                state.card_idx = (state.card_idx + 1) % CARDS.len();
                state.revealed = false;
            }
        }
    }
}

fn setup_study(world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(StudyUiState {
        card_idx: 0,
        revealed: false,
        active_ts: "04:18",
        mastered: 1,
        review: 0,
    });
    schedule.add_systems(handle_study);
}

fn project_study(world: &mut World) -> StudyUiState {
    world.resource::<StudyUiState>().clone()
}

#[component]
pub fn StudyPdfDemo() -> Element {
    let host = use_ecs_host::<StudyUiState, StudyUiEvent>(setup_study, project_study);
    let state = host.state();
    let (question, answer, citation) = CARDS[state.card_idx % CARDS.len()];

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
                    "Mastered: {state.mastered} · Review: {state.review}"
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
                        class: if state.active_ts == ts {
                            "cursor-pointer rounded-full bg-text px-2.5 py-0.5 font-mono text-[10px] font-medium text-bg"
                        } else {
                            "cursor-pointer rounded-full border border-border bg-surface px-2.5 py-0.5 font-mono text-[10px] text-text-muted hover:text-text"
                        },
                        onclick: {
                            let host = host.clone();
                            move |_| host.send(StudyUiEvent::SelectTimestamp(ts))
                        },
                        "[{ts}] {label}"
                    }
                }
            }

            div { class: "flex flex-1 flex-col justify-between gap-3 rounded-xl border border-border-strong bg-surface/40 p-4",
                div {
                    p { class: "font-mono text-[10px] uppercase tracking-[0.08em] text-text-faint",
                        "Active Recall · Card {(state.card_idx % CARDS.len()) + 1}/{CARDS.len()}"
                    }
                    p { class: "mt-1.5 text-sm font-medium text-text", "{question}" }
                    if state.revealed {
                        p { class: "mt-2 rounded-lg border border-border bg-bg p-3 text-xs leading-relaxed text-text-muted",
                            "{answer}"
                        }
                    }
                }

                div { class: "flex flex-wrap items-center gap-2",
                    if !state.revealed {
                        button {
                            r#type: "button",
                            class: "cursor-pointer rounded-lg bg-text px-3 py-1.5 text-xs font-medium text-bg hover:opacity-90",
                            onclick: {
                                let host = host.clone();
                                move |_| host.send(StudyUiEvent::Reveal)
                            },
                            "Reveal Answer"
                        }
                    } else {
                        button {
                            r#type: "button",
                            class: "cursor-pointer rounded-lg bg-text px-3 py-1.5 text-xs font-medium text-bg hover:opacity-90",
                            onclick: {
                                let host = host.clone();
                                move |_| host.send(StudyUiEvent::Grade { mastered: true })
                            },
                            "Got it →"
                        }
                        button {
                            r#type: "button",
                            class: "cursor-pointer rounded-lg border border-border bg-bg px-3 py-1.5 text-xs font-medium text-text-muted hover:text-text",
                            onclick: {
                                let host = host.clone();
                                move |_| host.send(StudyUiEvent::Grade { mastered: false })
                            },
                            "{t(\"demo-interactive-reset\")}"
                        }
                    }
                }
            }
        }
    }
}
