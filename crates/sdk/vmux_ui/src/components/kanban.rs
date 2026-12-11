use crate::cn::cn;
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KanbanCard {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub badge: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KanbanColumn {
    pub id: String,
    pub title: String,
    pub cards: Vec<KanbanCard>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KanbanMoveIntent {
    pub card_id: String,
    pub target_column_id: String,
    pub target_index: usize,
}

#[component]
pub fn KanbanBoard(
    columns: Vec<KanbanColumn>,
    #[props(default)] on_card_click: Option<EventHandler<String>>,
    #[props(default)] on_move_card: Option<EventHandler<KanbanMoveIntent>>,
    #[props(default)] class: String,
) -> Element {
    let column_ids: Vec<String> = columns.iter().map(|col| col.id.clone()).collect();
    rsx! {
        div {
            "data-vmux-kanban-board": "",
            class: cn(["flex gap-3 overflow-x-auto pb-2", class.as_str()]),
            for (col_idx, column) in columns.into_iter().enumerate() {
                {
                    let next_col = column_ids.get(col_idx + 1).cloned();
                    let prev_col = col_idx.checked_sub(1).and_then(|idx| column_ids.get(idx).cloned());
                    rsx! {
                        section {
                            key: "col-{column.id}",
                            "data-vmux-kanban-column": "{column.id}",
                            class: "flex w-64 shrink-0 flex-col gap-2 rounded-lg bg-foreground/[0.03] p-2.5 ring-1 ring-border/60",
                            div { class: "flex items-center justify-between px-1",
                                h3 { class: "truncate text-ui-xs font-semibold text-foreground", "{column.title}" }
                                span { class: "rounded-full bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground", "{column.cards.len()}" }
                            }
                            if column.cards.is_empty() {
                                div { class: "rounded-md border border-dashed border-border/60 px-3 py-6 text-center text-[11px] text-muted-foreground",
                                    {translate("kanban-empty-column")}
                                }
                            } else {
                                div { class: "flex flex-col gap-2",
                                    for card in column.cards {
                                        {
                                            let click_id = card.id.clone();
                                            let prev_id = card.id.clone();
                                            let next_id = card.id.clone();
                                            let prev_target = prev_col.clone();
                                            let next_target = next_col.clone();
                                            rsx! {
                                                article {
                                                    key: "card-{card.id}",
                                                    class: "rounded-lg bg-card p-2.5 text-ui-xs text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.03)] ring-1 ring-border/65 transition-[box-shadow,transform,border-color] duration-150 ease-out hover:shadow-xs hover:ring-border",
                                                    onclick: move |_| {
                                                        if let Some(handler) = on_card_click {
                                                            handler.call(click_id.clone());
                                                        }
                                                    },
                                                    div { class: "flex items-start justify-between gap-2",
                                                        p { class: "font-medium text-foreground", "{card.title}" }
                                                        if let Some(badge) = &card.badge {
                                                            span { class: "shrink-0 rounded bg-primary/10 px-1.5 py-0.5 text-[10px] font-medium text-primary", "{badge}" }
                                                        }
                                                    }
                                                    if let Some(subtitle) = &card.subtitle {
                                                        p { class: "mt-1 text-[11px] text-muted-foreground", "{subtitle}" }
                                                    }
                                                    if let Some(handler) = on_move_card {
                                                        div {
                                                            class: "mt-2 flex items-center justify-end gap-1",
                                                            onclick: move |event: MouseEvent| event.stop_propagation(),
                                                            if let Some(target) = prev_target {
                                                                button {
                                                                    r#type: "button",
                                                                    aria_label: translate("kanban-move-prev"),
                                                                    class: "cursor-pointer rounded bg-foreground/[0.05] px-1.5 py-0.5 text-[10px] text-muted-foreground hover:bg-foreground/[0.09] hover:text-foreground",
                                                                    onclick: move |_| {
                                                                        handler.call(KanbanMoveIntent {
                                                                            card_id: prev_id.clone(),
                                                                            target_column_id: target.clone(),
                                                                            target_index: 0,
                                                                        });
                                                                    },
                                                                    "←"
                                                                }
                                                            }
                                                            if let Some(target) = next_target {
                                                                button {
                                                                    r#type: "button",
                                                                    aria_label: translate("kanban-move-next"),
                                                                    class: "cursor-pointer rounded bg-foreground/[0.05] px-1.5 py-0.5 text-[10px] text-muted-foreground hover:bg-foreground/[0.09] hover:text-foreground",
                                                                    onclick: move |_| {
                                                                        handler.call(KanbanMoveIntent {
                                                                            card_id: next_id.clone(),
                                                                            target_column_id: target.clone(),
                                                                            target_index: 0,
                                                                        });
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
        }
    }
}
