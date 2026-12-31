#![allow(non_snake_case)]

use std::collections::BTreeSet;
use vmux_ui::hooks::use_ui_selector;

use dioxus::prelude::*;
use vmux_api::workflow::{ActiveWorkflowRunRow, WorkflowRow};
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::favicon::Favicon;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use super::popup::ToolbarPopupPanel;
use super::state::LayoutUi;
use crate::event::ActiveSession;
use context::{SessionIdentity, TabActions, TabContextLabel};
use row::{ActiveWorkflowCard, TabActionRow, WorkflowCard};

mod context;
mod row;

#[derive(Clone, Copy)]
pub(super) struct WorkflowModalHandle {
    pub(super) open: Signal<bool>,
}

pub(super) fn use_workflow_modal_handle() {
    let open = use_signal(|| false);
    use_context_provider(|| WorkflowModalHandle { open });
}

#[component]
pub(super) fn AgentWorkflowMenu(
    workflows: Vec<WorkflowRow>,
    active_workflow: Option<ActiveWorkflowRunRow>,
    active_session: Option<ActiveSession>,
    active_url: String,
) -> Element {
    let mut modal = use_context::<WorkflowModalHandle>();
    if workflows.is_empty()
        && active_workflow.is_none()
        && active_session.is_none()
        && active_url.trim().is_empty()
    {
        return rsx! {};
    }
    let (identicon_seed, session_title): (String, String) = SessionIdentity(
        active_session.as_ref(),
        active_workflow.as_ref(),
        &active_url,
    )
    .into();
    let is_running = active_workflow.is_some();
    let needs_approval = active_workflow
        .as_ref()
        .is_some_and(|run| run.awaiting_approval);
    let trigger_class = if needs_approval {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-warning/10 ring-1 ring-inset ring-warning/40 transition-colors hover:bg-warning/15"
    } else if is_running {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-foreground/[0.08] ring-1 ring-inset ring-border/70 transition-colors hover:bg-foreground/[0.12]"
    } else if (modal.open)() {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-foreground/[0.09] transition-colors"
    } else {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors hover:bg-glass-hover"
    };

    rsx! {
        button {
            r#type: "button",
            aria_label: "{session_title}",
            aria_expanded: (modal.open)(),
            title: "{session_title}",
            class: "{trigger_class}",
            onclick: move |_| modal.open.set(!(modal.open)()),
            IdentityOrb {
                seed: identicon_seed,
                alt: session_title.clone(),
                class: "size-4 shrink-0".to_string(),
            }
            if is_running {
                span {
                    class: if needs_approval {
                        "pointer-events-none absolute right-1 top-1 size-1.5 rounded-full bg-warning animate-pulse"
                    } else {
                        "pointer-events-none absolute right-1 top-1 size-1.5 rounded-full bg-success animate-pulse"
                    },
                }
            }
        }
    }
}

#[component]
pub(super) fn WorkflowPopup() -> Element {
    let mut modal = use_context::<WorkflowModalHandle>();
    if !(modal.open)() {
        return rsx! {};
    }
    let state = use_ui_selector(use_context::<LayoutUi>().binding, |ui| {
        let active_url = ui
            .stacks
            .as_ref()
            .and_then(|stacks| stacks.stacks.iter().find(|row| row.is_active))
            .or(ui.header.active.as_ref())
            .map(|row| row.url.clone())
            .unwrap_or_default();
        (
            ui.header.workflows.clone(),
            ui.header.active_workflow.clone(),
            ui.active_session.clone(),
            active_url,
        )
    });
    let (workflows, active_workflow, active_session, active_url) = state();
    if workflows.is_empty()
        && active_workflow.is_none()
        && active_session.is_none()
        && active_url.trim().is_empty()
    {
        return rsx! {};
    }
    let mut selected_id = use_signal(String::new);
    let mut enabled_tools = use_signal(BTreeSet::<String>::new);
    let (identicon_seed, session_title): (String, String) = SessionIdentity(
        active_session.as_ref(),
        active_workflow.as_ref(),
        &active_url,
    )
    .into();
    let context_label = String::from(TabContextLabel(&active_url));
    let tab_actions = Vec::from(TabActions(&active_url));

    rsx! {
        ToolbarPopupPanel {
            overlay_id: "agent-workflows".to_string(),
            label: session_title.clone(),
            on_close: move |_| modal.open.set(false),
            header { class: "flex h-10 shrink-0 items-center gap-2 border-b border-border/60 px-3",
                IdentityOrb {
                    seed: identicon_seed,
                    alt: session_title.clone(),
                    class: "size-4 shrink-0".to_string(),
                }
                span { class: "min-w-0 flex-1 truncate text-xs font-semibold text-foreground",
                    "{session_title}"
                }
                if !context_label.is_empty() {
                    span { class: "inline-flex max-w-36 shrink-0 items-center gap-1 truncate rounded-md border border-border/60 bg-card/70 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                        Favicon {
                            favicon_url: String::new(),
                            url: active_url.clone(),
                            class: Some("size-3 shrink-0 rounded-xs object-contain".to_string()),
                            globe_class: Some("size-3 shrink-0 text-muted-foreground".to_string()),
                            app_scheme: Some("vmux".to_string()),
                        }
                        span { class: "truncate", "{context_label}" }
                    }
                }
                button {
                    r#type: "button",
                    aria_label: translate("common-close"),
                    class: "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.08] hover:text-foreground",
                    onclick: move |_| modal.open.set(false),
                    LineIconView { icon: LineIcon::X, class: "size-3.5".to_string() }
                }
            }
            div { class: "flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-2.5",
                if let Some(run) = active_workflow {
                    ActiveWorkflowCard { run, on_done: move |_| modal.open.set(false) }
                }
                if !tab_actions.is_empty() {
                    div { class: "flex flex-col gap-1",
                        p { class: "px-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted-foreground",
                            "{translate(\"layout-tab-actions-heading\")}"
                        }
                        div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/45 divide-y divide-border/50",
                            for action in tab_actions {
                                TabActionRow {
                                    key: "{action.id}",
                                    action,
                                    active_url: active_url.clone(),
                                    on_done: move |_| modal.open.set(false),
                                }
                            }
                        }
                    }
                }
                if !workflows.is_empty() {
                    div { class: "flex flex-col gap-1",
                        p { class: "px-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted-foreground",
                            "{translate(\"layout-agent-workflows\")}"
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
                                    on_done: move |_| modal.open.set(false),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
