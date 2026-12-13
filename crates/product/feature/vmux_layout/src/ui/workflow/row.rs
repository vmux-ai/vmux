#![allow(non_snake_case)]

use std::collections::BTreeSet;

use dioxus::prelude::*;
use vmux_api::command_bar::PromptRequest;
use vmux_api::workflow::{
    ActiveWorkflowRunRow, CancelWorkflowRunRequest, OpenWorkflowSessionRequest, RunWorkflowRequest,
    WorkflowRow,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use super::context::TabAction;

#[component]
pub(super) fn TabActionRow(
    action: TabAction,
    active_url: String,
    on_done: EventHandler<()>,
) -> Element {
    let prompt = action.prompt.clone();
    let label = translate(action.label_key);
    rsx! {
        button {
            r#type: "button",
            class: "flex w-full cursor-pointer items-center gap-2 px-2.5 py-2 text-left text-xs text-foreground transition-colors hover:bg-foreground/[0.05]",
            onclick: move |_| {
                let _ = send(&PromptRequest {
                    text: prompt.clone(),
                    target_url: (!active_url.is_empty()).then(|| active_url.clone()),
                    attachments: Vec::new(),
                });
                on_done.call(());
            },
            LineIconView { icon: action.icon, class: "size-3.5 shrink-0 text-muted-foreground".to_string() }
            span { class: "min-w-0 flex-1 truncate font-medium", "{label}" }
            LineIconView { icon: LineIcon::Play, class: "size-2.5 shrink-0 text-muted-foreground/70".to_string() }
        }
    }
}

#[component]
pub(super) fn ActiveWorkflowCard(run: ActiveWorkflowRunRow, on_done: EventHandler<()>) -> Element {
    let open_id = run.run_id.clone();
    let cancel_id = run.run_id.clone();
    rsx! {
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
                    onclick: move |_| {
                        let _ = send(&OpenWorkflowSessionRequest { run_id: open_id.clone() });
                        on_done.call(());
                    },
                    "{translate(\"layout-workflow-open-session\")}"
                }
                button {
                    r#type: "button",
                    class: "inline-flex h-7 cursor-pointer items-center justify-center rounded-md border border-border/70 bg-card px-2.5 text-[11px] text-muted-foreground transition-colors hover:border-foreground/25 hover:text-foreground",
                    onclick: move |_| {
                        let _ = send(&CancelWorkflowRunRequest { run_id: cancel_id.clone() });
                        on_done.call(());
                    },
                    "{translate(\"layout-workflow-cancel\")}"
                }
            }
        }
    }
}

#[component]
pub(super) fn WorkflowCard(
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

    let icon = match workflow.slash.as_str() {
        "make-pr" => LineIcon::GitPullRequest,
        "note" => LineIcon::Notebook,
        "quiz" => LineIcon::BookOpen,
        "transcript" => LineIcon::Clock,
        "watch" => LineIcon::Search,
        _ => LineIcon::Play,
    };
    let tooltip = if workflow.description.is_empty() {
        workflow.title.clone()
    } else {
        workflow.description.clone()
    };

    rsx! {
        div { class: if is_selected { "bg-foreground/[0.03]" } else { "transition-colors hover:bg-foreground/[0.04]" },
            div { class: "flex items-center gap-1 pr-1.5",
                button {
                    r#type: "button",
                    title: "{tooltip}",
                    class: "flex min-w-0 flex-1 cursor-pointer items-center gap-2 px-2.5 py-2 text-left text-xs text-foreground",
                    onclick: move |_| {
                        let _ = send(&RunWorkflowRequest {
                            workflow_id: id_for_quick.clone(),
                            target_url: (!active_url_for_quick.is_empty()).then(|| active_url_for_quick.clone()),
                            selected_tools: default_tools_for_quick.clone(),
                            extra_prompt: None,
                        });
                        on_done.call(());
                    },
                    LineIconView { icon, class: "size-3.5 shrink-0 text-muted-foreground".to_string() }
                    span { class: "min-w-0 flex-1 truncate font-medium", "{workflow.title}" }
                    if !workflow.slash.is_empty() {
                        span { class: "shrink-0 font-mono text-[10px] text-muted-foreground/80",
                            "/{workflow.slash}"
                        }
                    }
                }
                if !all_tools.is_empty() {
                    button {
                        r#type: "button",
                        aria_label: translate("layout-workflow-tools"),
                        title: translate("layout-workflow-tools"),
                        class: if is_selected {
                            "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md bg-foreground/[0.09] text-foreground transition-colors"
                        } else {
                            "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground/70 transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                        },
                        onclick: move |_| {
                            if is_selected {
                                on_select.call((String::new(), BTreeSet::new()));
                            } else {
                                on_select.call((id_for_select.clone(), defaults_for_select.clone()));
                            }
                        },
                        LineIconView { icon: LineIcon::Ellipsis, class: "size-3".to_string() }
                    }
                }
            }
            if is_selected {
                div { class: "flex flex-col gap-2 border-t border-border/50 px-2.5 pb-2.5 pt-2",
                    if !workflow.description.is_empty() {
                        p { class: "text-[11px] leading-snug text-muted-foreground",
                            "{workflow.description}"
                        }
                    }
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
