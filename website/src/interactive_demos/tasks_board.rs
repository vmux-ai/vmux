use dioxus::prelude::*;

use crate::i18n::t;

#[derive(Clone, PartialEq, Eq)]
struct TaskCard {
    id: &'static str,
    key: &'static str,
    title: &'static str,
    priority: &'static str,
    column: usize,
}

const TASK_COLUMNS: &[&str] = &["Backlog", "In Progress", "In Review", "Done"];

fn initial_tasks() -> Vec<TaskCard> {
    vec![
        TaskCard {
            id: "t1",
            key: "VMX-741",
            title: "Preserve default pins in demo runner",
            priority: "High",
            column: 3,
        },
        TaskCard {
            id: "t2",
            key: "VMX-742",
            title: "Add browser_click & scroll steps",
            priority: "High",
            column: 2,
        },
        TaskCard {
            id: "t3",
            key: "VMX-743",
            title: "Embed interactive UI demos",
            priority: "Medium",
            column: 1,
        },
        TaskCard {
            id: "t4",
            key: "VMX-744",
            title: "Record live /note Knowledge flow",
            priority: "Medium",
            column: 0,
        },
    ]
}

#[component]
pub fn TasksBoardDemo() -> Element {
    let mut tasks = use_signal(initial_tasks);
    let mut launched = use_signal(|| None::<String>);

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-1.5 text-xs",
                span { class: "font-mono text-[11px] text-text-muted", "vmux://tasks/" }
                if let Some(session_msg) = launched() {
                    div { class: "flex items-center gap-2 text-[11px] text-emerald-600 dark:text-emerald-400",
                        span { class: "font-mono", "✦ {session_msg}" }
                        button {
                            r#type: "button",
                            class: "cursor-pointer text-[10px] text-text underline",
                            onclick: move |_| launched.set(None),
                            "{t(\"demo-interactive-reset\")}"
                        }
                    }
                } else {
                    span { class: "font-mono text-[10px] text-text-faint", "Markdown · Git worktrees" }
                }
            }

            div { class: "grid flex-1 gap-2 sm:grid-cols-2 xl:grid-cols-4",
                for (col_idx, col_name) in TASK_COLUMNS.iter().enumerate() {
                    {
                        let col_tasks: Vec<TaskCard> = tasks
                            .read()
                            .iter()
                            .filter(|item| item.column == col_idx)
                            .cloned()
                            .collect();
                        rsx! {
                            section {
                                key: "{col_name}",
                                class: "flex flex-col rounded-xl border border-border bg-surface/50",
                                header { class: "flex items-center justify-between border-b border-border px-2.5 py-2",
                                    h3 { class: "truncate text-[11px] font-semibold text-text", "{col_name}" }
                                    span { class: "rounded-full border border-border bg-bg px-1.5 font-mono text-[10px] text-text-muted",
                                        "{col_tasks.len()}"
                                    }
                                }
                                div { class: "flex flex-1 flex-col gap-2 p-2",
                                    for card in col_tasks {
                                        {
                                            let card_id = card.id;
                                            let launch_label = format!("Worktree {} started", card.key.to_ascii_lowercase());
                                            rsx! {
                                                div {
                                                    key: "{card.id}",
                                                    class: "flex flex-col gap-1.5 rounded-lg border border-border bg-bg p-2.5",
                                                    div { class: "flex items-center justify-between gap-1",
                                                        span { class: "font-mono text-[10px] text-text-faint", "{card.key}" }
                                                        span { class: "rounded-full border border-border bg-surface px-1.5 py-0.25 text-[9px] text-text-muted",
                                                            "{card.priority}"
                                                        }
                                                    }
                                                    p { class: "text-[11px] font-medium leading-snug text-text", "{card.title}" }
                                                    div { class: "flex items-center justify-between gap-1 pt-1",
                                                        button {
                                                            r#type: "button",
                                                            class: "cursor-pointer rounded border border-border bg-surface px-1.5 py-0.5 font-mono text-[9px] font-medium text-text hover:bg-text hover:text-bg",
                                                            onclick: move |_| launched.set(Some(launch_label.clone())),
                                                            "▶ {t(\"demo-toolbar-run\")}"
                                                        }
                                                        div { class: "flex items-center gap-0.5",
                                                            if col_idx > 0 {
                                                                button {
                                                                    r#type: "button",
                                                                    class: "cursor-pointer rounded border border-border px-1 py-0.25 text-[10px] text-text-muted hover:text-text",
                                                                    aria_label: "Move left",
                                                                    onclick: move |_| {
                                                                        if let Some(item) = tasks.write().iter_mut().find(|c| c.id == card_id) {
                                                                            item.column = item.column.saturating_sub(1);
                                                                        }
                                                                    },
                                                                    "←"
                                                                }
                                                            }
                                                            if col_idx + 1 < TASK_COLUMNS.len() {
                                                                button {
                                                                    r#type: "button",
                                                                    class: "cursor-pointer rounded border border-border px-1 py-0.25 text-[10px] text-text-muted hover:text-text",
                                                                    aria_label: "Move right",
                                                                    onclick: move |_| {
                                                                        if let Some(item) = tasks.write().iter_mut().find(|c| c.id == card_id) {
                                                                            item.column = (item.column + 1).min(TASK_COLUMNS.len() - 1);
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
        }
    }
}
