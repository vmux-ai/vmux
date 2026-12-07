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
use vmux_ui::icon::{LineIcon, LineIconView};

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
    if workflows.is_empty() && active_workflow.is_none() {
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
    let trimmed_url = active_url.trim();
    let context_label = if let Some(rest) = trimmed_url
        .strip_prefix("https://")
        .or_else(|| trimmed_url.strip_prefix("http://"))
    {
        rest.split('/').next().unwrap_or(rest).to_string()
    } else if let Some(path) = trimmed_url.strip_prefix("file://") {
        path.rsplit('/')
            .find(|segment| !segment.is_empty())
            .unwrap_or("file")
            .to_string()
    } else if let Some(rest) = trimmed_url.strip_prefix("vmux://") {
        rest.split('/').next().unwrap_or(rest).to_string()
    } else {
        String::new()
    };
    let trigger_class = if needs_approval {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md border border-warning/40 bg-warning/10 text-warning transition-colors hover:bg-warning/15"
    } else if is_running {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border/70 bg-foreground/[0.08] text-foreground transition-colors hover:bg-foreground/[0.12]"
    } else if open() {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-foreground/[0.09] text-foreground transition-colors"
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
                "data-vmux-dropdown-trigger": "true",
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
                            "absolute right-1 top-1 size-1.5 rounded-full bg-warning animate-pulse"
                        } else {
                            "absolute right-1 top-1 size-1.5 rounded-full bg-success animate-pulse"
                        },
                    }
                }
            }
            if open() {
                DropdownPopup {
                    align: DropdownAlign::End,
                    class: "w-80 max-w-[calc(100vw-1rem)] overflow-hidden rounded-xl border border-border/70 bg-popover p-0 shadow-xl",
                    header { class: "flex items-center justify-between gap-2 border-b border-border/60 px-3 py-2.5",
                        div { class: "flex min-w-0 items-center gap-1.5",
                            Icon { class: "size-3.5 shrink-0 text-foreground/80",
                                path { d: "M12 3l1.9 4.6L18.5 9.5l-4.6 1.9L12 16l-1.9-4.6L5.5 9.5l4.6-1.9z" }
                            }
                            span { class: "truncate text-xs font-semibold text-foreground",
                                "{translate(\"layout-agent-workflows\")}"
                            }
                        }
                        if !context_label.is_empty() {
                            span { class: "max-w-32 shrink-0 truncate rounded-md border border-border/60 bg-card/70 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                                "{context_label}"
                            }
                        }
                    }
                    div { class: "flex max-h-96 flex-col gap-2 overflow-y-auto p-2",
                        if let Some(run) = active_workflow.clone() {
                            div { class: "rounded-lg border border-border/70 bg-card/60 p-2.5 text-xs",
                                div { class: "flex items-center justify-between gap-2",
                                    span { class: "truncate font-medium text-foreground", "{run.title}" }
                                    span { class: "shrink-0 font-mono text-[10px] text-muted-foreground",
                                        "{translate(\"layout-workflow-running\")}"
                                    }
                                }
                                div { class: "mt-2 flex items-center gap-1.5",
                                    button {
                                        r#type: "button",
                                        class: "vmux-primary-action inline-flex h-7 flex-1 cursor-pointer items-center justify-center rounded-md px-2.5 text-[11px] font-medium",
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
                                        class: "inline-flex h-7 cursor-pointer items-center justify-center rounded-md border border-border/70 bg-card px-2.5 text-[11px] text-muted-foreground transition-colors hover:border-foreground/25 hover:text-foreground",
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
                        div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/45 divide-y divide-border/50",
                            for workflow in workflows {
                                WorkflowCard {
                                    key: "{workflow.id}",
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
    let is_selected = selected == workflow.id;
    let all_tools: Vec<String> = workflow
        .default_tools
        .iter()
        .chain(workflow.optional_tools.iter())
        .cloned()
        .collect();
    let id_for_select = workflow.id.clone();
    let defaults_for_select: BTreeSet<String> = workflow.default_tools.iter().cloned().collect();
    let id_for_quick = workflow.id.clone();
    let default_tools_for_quick = workflow.default_tools.clone();
    let active_url_for_quick = active_url.clone();
    let id_for_run = workflow.id.clone();

    rsx! {
        div { class: if is_selected { "bg-foreground/[0.03] p-2.5" } else { "p-2.5 transition-colors hover:bg-foreground/[0.025]" },
            div { class: "flex items-start justify-between gap-2",
                button {
                    r#type: "button",
                    class: "flex min-w-0 flex-1 cursor-pointer flex-col text-left",
                    onclick: move |_| {
                        if is_selected {
                            on_select.call((String::new(), BTreeSet::new()));
                        } else {
                            on_select.call((id_for_select.clone(), defaults_for_select.clone()));
                        }
                    },
                    div { class: "flex items-center gap-1.5",
                        span { class: "truncate text-xs font-medium text-foreground", "{workflow.title}" }
                        if !workflow.slash.is_empty() {
                            span { class: "shrink-0 rounded border border-border/60 bg-background/70 px-1 py-px font-mono text-[9px] text-muted-foreground",
                                "/{workflow.slash}"
                            }
                        }
                    }
                    if !workflow.description.is_empty() {
                        p { class: "mt-0.5 line-clamp-2 text-[11px] leading-snug text-muted-foreground",
                            "{workflow.description}"
                        }
                    }
                }
                if !is_selected {
                    button {
                        r#type: "button",
                        class: "mt-0.5 inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-md border border-border/70 bg-card px-2 text-[10px] font-medium text-foreground transition-colors hover:border-foreground/25 hover:bg-foreground/[0.06]",
                        title: translate("layout-workflow-run"),
                        onclick: move |_| {
                            let _ = send(&RunWorkflowRequest {
                                workflow_id: id_for_quick.clone(),
                                target_url: (!active_url_for_quick.is_empty()).then(|| active_url_for_quick.clone()),
                                selected_tools: default_tools_for_quick.clone(),
                                extra_prompt: None,
                            });
                            on_done.call(());
                        },
                        LineIconView { icon: LineIcon::Play, class: "size-2.5".to_string() }
                        "{translate(\"layout-workflow-run\")}"
                    }
                }
            }
            if is_selected {
                div { class: "mt-2 flex flex-col gap-2 border-t border-border/50 pt-2",
                    if !all_tools.is_empty() {
                        p { class: "text-[10px] font-medium uppercase tracking-[0.06em] text-muted-foreground",
                            "{translate(\"layout-workflow-tools\")}"
                        }
                        div { class: "flex flex-wrap gap-1.5",
                            for tool in all_tools {
                                label {
                                    class: "inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-border/70 bg-background px-2 py-0.5 text-[10px] text-foreground",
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
                    }
                    button {
                        r#type: "button",
                        class: "vmux-primary-action inline-flex h-7 w-full cursor-pointer items-center justify-center gap-1.5 rounded-md px-3 text-[11px] font-medium",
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
                        LineIconView { icon: LineIcon::Play, class: "size-3".to_string() }
                        "{translate(\"layout-workflow-run\")}"
                    }
                }
            }
        }
    }
}
