use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;

use super::ecs_bridge::use_ecs_host;
use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KnowledgeTab {
    Note,
    Kanban,
    Diff,
}

#[derive(Component, Clone, PartialEq, Eq)]
struct KanbanCard {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    tag: &'static str,
    column: usize,
    order: usize,
}

#[derive(Resource, Clone, Copy)]
struct ActiveKnowledgeTab(KnowledgeTab);

#[derive(Message, Clone, Copy)]
enum KnowledgeUiEvent {
    SetTab(KnowledgeTab),
    MoveCard { id: &'static str, delta: isize },
}

#[derive(Clone, PartialEq, Eq)]
struct KnowledgeUiState {
    tab: KnowledgeTab,
    cards: Vec<KanbanCard>,
}

const COLUMNS: &[&str] = &["Research", "Shortlist", "Booked"];

fn handle_knowledge(
    mut events: MessageReader<KnowledgeUiEvent>,
    mut active_tab: ResMut<ActiveKnowledgeTab>,
    mut cards: Query<&mut KanbanCard>,
) {
    for event in events.read() {
        match *event {
            KnowledgeUiEvent::SetTab(tab) => active_tab.0 = tab,
            KnowledgeUiEvent::MoveCard { id, delta } => {
                for mut card in &mut cards {
                    if card.id == id {
                        let next = (card.column as isize + delta)
                            .clamp(0, (COLUMNS.len() - 1) as isize)
                            as usize;
                        card.column = next;
                    }
                }
            }
        }
    }
}

fn setup_knowledge(initial_tab: KnowledgeTab, world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(ActiveKnowledgeTab(initial_tab));
    for (order, card) in [
        KanbanCard {
            id: "flights",
            title: "Lisbon Weekend Flights",
            subtitle: "TAP €238 · 10kg cabin bag included",
            tag: "#flights",
            column: 1,
            order: 0,
        },
        KanbanCard {
            id: "hotel",
            title: "Baixa / Alfama Stay",
            subtitle: "Walkable to Tram 28 & Rossio",
            tag: "#hotel",
            column: 0,
            order: 1,
        },
        KanbanCard {
            id: "cafe",
            title: "Time Out & Pastéis Map",
            subtitle: "3 pinned stops · OpenStreetMap coords",
            tag: "#map",
            column: 2,
            order: 2,
        },
    ]
    .into_iter()
    .enumerate()
    {
        world.spawn(KanbanCard { order, ..card });
    }
    schedule.add_systems(handle_knowledge);
}

fn project_knowledge(world: &mut World) -> KnowledgeUiState {
    let tab = world.resource::<ActiveKnowledgeTab>().0;
    let mut query = world.query::<&KanbanCard>();
    let mut cards: Vec<KanbanCard> = query.iter(world).cloned().collect();
    cards.sort_by_key(|c| c.order);
    KnowledgeUiState { tab, cards }
}

#[component]
pub fn KnowledgeNoteDemo(initial_tab: KnowledgeTab) -> Element {
    let host = use_ecs_host::<KnowledgeUiState, KnowledgeUiEvent>(
        move |world, schedule| setup_knowledge(initial_tab, world, schedule),
        project_knowledge,
    );
    let state = host.state();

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
                            class: if state.tab == target {
                                "cursor-pointer rounded-md bg-text px-2.5 py-1 text-[11px] font-medium text-bg"
                            } else {
                                "cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium text-text-muted hover:bg-bg hover:text-text"
                            },
                            onclick: {
                                let host = host.clone();
                                move |_| host.send(KnowledgeUiEvent::SetTab(target))
                            },
                            "{t(label_key)}"
                        }
                    }
                }
            }

            match state.tab {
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
                                let col_cards: Vec<KanbanCard> = state
                                    .cards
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
                                                                            onclick: {
                                                                                let host = host.clone();
                                                                                move |_| host.send(KnowledgeUiEvent::MoveCard { id: card_id, delta: -1 })
                                                                            },
                                                                            "←"
                                                                        }
                                                                    }
                                                                    if col_idx + 1 < COLUMNS.len() {
                                                                        button {
                                                                            r#type: "button",
                                                                            class: "cursor-pointer rounded border border-border px-1.5 py-0.5 text-[10px] text-text-muted hover:bg-surface hover:text-text",
                                                                            aria_label: "Move right",
                                                                            onclick: {
                                                                                let host = host.clone();
                                                                                move |_| host.send(KnowledgeUiEvent::MoveCard { id: card_id, delta: 1 })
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[test]
    fn knowledge_ecs_moves_kanban_card_entity_across_columns() {
        let mut world = World::new();
        world.insert_resource(Messages::<KnowledgeUiEvent>::default());
        let mut schedule = Schedule::default();
        setup_knowledge(KnowledgeTab::Kanban, &mut world, &mut schedule);

        world.write_message(KnowledgeUiEvent::MoveCard {
            id: "hotel",
            delta: 1,
        });
        schedule.run(&mut world);

        let snap = project_knowledge(&mut world);
        let hotel = snap.cards.iter().find(|c| c.id == "hotel").unwrap();
        assert_eq!(hotel.column, 1);
    }
}
