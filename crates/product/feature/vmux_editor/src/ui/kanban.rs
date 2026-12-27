use dioxus::prelude::*;
use vmux_api::knowledge::{
    KnowledgeKanbanCard, KnowledgeKanbanColumn, KnowledgeKanbanMoveRequest, KnowledgeKanbanState,
};
use vmux_contract::event::FileDirectoryOpenRequest;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

#[component]
pub(super) fn KnowledgeKanbanPane(state: KnowledgeKanbanState) -> Element {
    let statuses: Vec<String> = state
        .columns
        .iter()
        .map(|column| column.status.clone())
        .collect();
    rsx! {
        div { class: "flex min-h-0 flex-1 flex-col bg-background text-foreground",
            if state.columns.is_empty() {
                div { class: "flex min-h-0 flex-1 items-center justify-center p-8 text-sm text-muted-foreground",
                    {translate("knowledge-kanban-empty")}
                }
            } else {
                div { class: "flex min-h-0 flex-1 items-start gap-3 overflow-x-auto overflow-y-hidden p-4",
                    for (index, column) in state.columns.into_iter().enumerate() {
                        KanbanColumnView {
                            key: "{column.status}",
                            column,
                            prev_status: index.checked_sub(1).and_then(|i| statuses.get(i).cloned()),
                            next_status: statuses.get(index + 1).cloned(),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn KanbanColumnView(
    column: KnowledgeKanbanColumn,
    prev_status: Option<String>,
    next_status: Option<String>,
) -> Element {
    let count = column.cards.len();
    rsx! {
        section { class: "flex max-h-full w-72 shrink-0 flex-col rounded-xl border border-border/60 bg-card/55",
            header { class: "flex items-center justify-between gap-2 border-b border-border/50 px-3 py-2.5",
                h2 { class: "truncate text-xs font-semibold tracking-tight text-foreground", "{column.status}" }
                span { class: "rounded-full border border-border/60 bg-background/70 px-2 py-0.5 text-[10px] tabular-nums text-muted-foreground",
                    "{count}"
                }
            }
            div { class: "flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-2.5",
                for card in column.cards {
                    KanbanCardView {
                        key: "{card.path}",
                        card,
                        prev_status: prev_status.clone(),
                        next_status: next_status.clone(),
                    }
                }
            }
        }
    }
}

#[component]
fn KanbanCardView(
    card: KnowledgeKanbanCard,
    prev_status: Option<String>,
    next_status: Option<String>,
) -> Element {
    let open_path = card.path.clone();
    let prev_path = card.path.clone();
    let next_path = card.path.clone();
    rsx! {
        div { class: "group flex flex-col gap-2 rounded-lg border border-border/60 bg-background/80 p-3 transition-colors hover:border-border",
            button {
                r#type: "button",
                class: "flex flex-col gap-1 text-left outline-none",
                onclick: move |_| {
                    let _ = send(&FileDirectoryOpenRequest { path: open_path.clone() });
                },
                span { class: "text-ui font-medium leading-snug text-foreground group-hover:underline", "{card.title}" }
                if !card.subtitle.is_empty() {
                    span { class: "line-clamp-2 text-ui-xs text-muted-foreground", "{card.subtitle}" }
                }
            }
            if !card.tags.is_empty() || !card.updated.is_empty() {
                div { class: "flex flex-wrap items-center gap-1",
                    for tag in card.tags.iter().take(3) {
                        span {
                            key: "{tag}",
                            class: "rounded-full border border-border/60 bg-foreground/[0.04] px-1.5 py-0.5 text-[10px] text-muted-foreground",
                            "#{tag}"
                        }
                    }
                    if !card.updated.is_empty() {
                        span { class: "ml-auto text-[10px] tabular-nums text-muted-foreground", "{card.updated}" }
                    }
                }
            }
            if prev_status.is_some() || next_status.is_some() {
                div { class: "flex items-center justify-between gap-1 border-t border-border/40 pt-2",
                    if let Some(target) = prev_status {
                        {
                            let label = target.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    class: "inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                                    title: format!("{} {}", translate("knowledge-kanban-move-to"), label),
                                    onclick: move |_| {
                                        let _ = send(&KnowledgeKanbanMoveRequest {
                                            path: prev_path.clone(),
                                            status: target.clone(),
                                        });
                                    },
                                    LineIconView { icon: LineIcon::ChevronLeft, class: "size-3".to_string() }
                                    span { class: "max-w-24 truncate", "{label}" }
                                }
                            }
                        }
                    } else {
                        span {}
                    }
                    if let Some(target) = next_status {
                        {
                            let label = target.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    class: "inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                                    title: format!("{} {}", translate("knowledge-kanban-move-to"), label),
                                    onclick: move |_| {
                                        let _ = send(&KnowledgeKanbanMoveRequest {
                                            path: next_path.clone(),
                                            status: target.clone(),
                                        });
                                    },
                                    span { class: "max-w-24 truncate", "{label}" }
                                    LineIconView { icon: LineIcon::ChevronRight, class: "size-3".to_string() }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
