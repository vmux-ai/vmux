#![allow(non_snake_case)]

use std::collections::BTreeSet;

use dioxus::prelude::*;
use vmux_api::workflow::{
    ActiveWorkflowRunRow, CancelWorkflowRunRequest, OpenWorkflowSessionRequest, RunWorkflowRequest,
    WorkflowRow,
};
use vmux_ui::components::dropdown::{DropdownAlign, DropdownPopup};
use vmux_ui::components::icon::Icon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::LayoutDropdown;

#[component]
pub(super) fn AgentWorkflowMenu(
    workflows: Vec<WorkflowRow>,
    active_workflow: Option<ActiveWorkflowRunRow>,
    active_url: String,
) -> Element {
    let mut open = use_signal(|| false);
    let mut selected_id = use_signal(String::new);
    let mut enabled_tools = use_signal(BTreeSet::<String>::new);
    let is_web = active_url.starts_with("http://") || active_url.starts_with("https://");
    if workflows.is_empty() || (!is_web && active_workflow.is_none()) {
        return rsx! {};
    }
    let current = workflows
        .iter()
        .find(|item| item.id == selected_id())
        .or_else(|| workflows.first())
        .cloned();
    let is_running = active_workflow.is_some();
    let needs_approval = active_workflow
        .as_ref()
        .is_some_and(|run| run.awaiting_approval);
    let trigger_class = if needs_approval {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-warning transition-colors hover:bg-glass-hover"
    } else if is_running {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-primary transition-colors hover:bg-glass-hover"
    } else {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-glass-hover hover:text-foreground"
    };

    rsx! {
        LayoutDropdown {
            id: "agent-workflows".to_string(),
            open: open(),
            class: "relative shrink-0".to_string(),
            on_dismiss: move |_| open.set(false),
            button {
                r#type: "button",
                aria_label: translate("layout-agent-workflows"),
                title: translate("layout-agent-workflows"),
                class: "{trigger_class}",
                onclick: move |_| {
                    let next = !open();
                    if next && let Some(workflow) = current.as_ref() {
                        selected_id.set(workflow.id.clone());
                        enabled_tools.set(workflow.default_tools.iter().cloned().collect());
                    }
                    open.set(next);
                },
                Icon { class: "h-4 w-4",
                    path { d: "M12 3l1.9 4.6L18.5 9.5l-4.6 1.9L12 16l-1.9-4.6L5.5 9.5l4.6-1.9z" }
                    path { d: "M5 17l.8 2 .2.5 2 .8-2 .8-.2.5-.8 2-.8-2-.2-.5-2-.8 2-.8.2-.5z" }
                }
                if is_running {
                    span {
                        class: if needs_approval {
                            "absolute right-1 top-1 h-1.5 w-1.5 rounded-full bg-warning"
                        } else {
                            "absolute right-1 top-1 h-1.5 w-1.5 rounded-full bg-primary"
                        },
                    }
                }
            }
            if open() {
                DropdownPopup {
                    align: DropdownAlign::End,
                    class: "w-72 p-2.5",
                    div { class: "flex flex-col gap-2.5",
                        p { class: "px-1 text-[11px] font-medium uppercase tracking-wider text-muted-foreground",
                            "{translate(\"layout-agent-workflows\")}"
                        }
                        if let Some(run) = active_workflow.clone() {
                            div { class: "rounded-lg border border-border bg-surface-subtle/60 p-2.5 text-xs",
                                p { class: "font-medium text-foreground", "{run.title}" }
                                p { class: "mt-0.5 text-muted-foreground",
                                    "{translate(\"layout-workflow-running\")}"
                                }
                                div { class: "mt-2 flex items-center gap-2",
                                    button {
                                        r#type: "button",
                                        class: "cursor-pointer rounded-md bg-primary/15 px-2.5 py-1 text-xs font-medium text-primary hover:bg-primary/25",
                                        onclick: {
                                            let run_id = run.run_id.clone();
                                            move |_| {
                                                let _ = send(&OpenWorkflowSessionRequest { run_id: run_id.clone() });
                                                open.set(false);
                                            }
                                        },
                                        "{translate(\"layout-workflow-open-session\")}"
                                    }
                                    button {
                                        r#type: "button",
                                        class: "cursor-pointer rounded-md border border-border px-2.5 py-1 text-xs text-muted-foreground hover:text-foreground",
                                        onclick: {
                                            let run_id = run.run_id.clone();
                                            move |_| {
                                                let _ = send(&CancelWorkflowRunRequest { run_id: run_id.clone() });
                                                open.set(false);
                                            }
                                        },
                                        "{translate(\"layout-workflow-cancel\")}"
                                    }
                                }
                            }
                        }
                        for workflow in workflows {
                            WorkflowCard {
                                workflow,
                                selected: selected_id(),
                                enabled_tools,
                                active_url: active_url.clone(),
                                on_select: move |(id, tools): (String, BTreeSet<String>)| {
                                    selected_id.set(id);
                                    enabled_tools.set(tools);
                                },
                                on_done: move |_| open.set(false),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowCard(
    workflow: WorkflowRow,
    selected: String,
    mut enabled_tools: Signal<BTreeSet<String>>,
    active_url: String,
    on_select: EventHandler<(String, BTreeSet<String>)>,
    on_done: EventHandler<()>,
) -> Element {
    let is_selected = selected == workflow.id || selected.is_empty();
    let all_tools: Vec<String> = workflow
        .default_tools
        .iter()
        .chain(workflow.optional_tools.iter())
        .cloned()
        .collect();
    let id_for_select = workflow.id.clone();
    let defaults_for_select: BTreeSet<String> = workflow.default_tools.iter().cloned().collect();
    let id_for_run = workflow.id.clone();

    rsx! {
        div {
            class: if is_selected {
                "rounded-lg border border-primary/40 bg-surface-subtle/50 p-2.5"
            } else {
                "rounded-lg border border-border/70 p-2.5 hover:bg-surface-subtle/30"
            },
            button {
                r#type: "button",
                class: "flex w-full cursor-pointer items-center justify-between gap-2 text-left",
                onclick: move |_| {
                    on_select.call((id_for_select.clone(), defaults_for_select.clone()));
                },
                span { class: "text-xs font-medium text-foreground", "{workflow.title}" }
                span { class: "rounded bg-surface-subtle px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                    "/{workflow.slash}"
                }
            }
            if !workflow.description.is_empty() {
                p { class: "mt-1 text-[11px] leading-snug text-muted-foreground",
                    "{workflow.description}"
                }
            }
            if is_selected {
                div { class: "mt-2 flex flex-col gap-1.5 border-t border-border/60 pt-2",
                    p { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground",
                        "{translate(\"layout-workflow-tools\")}"
                    }
                    div { class: "flex flex-wrap gap-1.5",
                        for tool in all_tools {
                            label {
                                class: "inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-border bg-background/60 px-2 py-0.5 text-[11px] text-foreground",
                                input {
                                    r#type: "checkbox",
                                    checked: enabled_tools.read().contains(&tool),
                                    onchange: {
                                        let tool_name = tool.clone();
                                        move |_| {
                                            let mut set = enabled_tools.write();
                                            if !set.remove(&tool_name) {
                                                set.insert(tool_name.clone());
                                            }
                                        }
                                    },
                                }
                                span { class: "font-mono text-[10px]", "{tool}" }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "mt-1.5 w-full cursor-pointer rounded-md bg-primary px-3 py-1.5 text-xs font-medium text-primary-foreground transition-opacity hover:opacity-90",
                        onclick: move |_| {
                            let selected_tools = enabled_tools.read().iter().cloned().collect();
                            let _ = send(&RunWorkflowRequest {
                                workflow_id: id_for_run.clone(),
                                target_url: (!active_url.is_empty()).then(|| active_url.clone()),
                                selected_tools,
                                extra_prompt: None,
                            });
                            on_done.call(());
                        },
                        "{translate(\"layout-workflow-run\")}"
                    }
                }
            }
        }
    }
}
