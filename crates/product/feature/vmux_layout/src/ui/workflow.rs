#![allow(non_snake_case)]

use std::collections::BTreeSet;

use dioxus::prelude::*;
use vmux_api::command_bar::PromptRequest;
use vmux_api::workflow::{
    ActiveWorkflowRunRow, CancelWorkflowRunRequest, OpenWorkflowSessionRequest, RunWorkflowRequest,
    WorkflowRow,
};
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::dropdown::{DropdownAlign, DropdownPopup};
use vmux_ui::favicon::Favicon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use super::LayoutDropdown;
use crate::event::ActiveSession;

#[derive(Clone, Debug, PartialEq, Eq)]
struct TabAction {
    id: &'static str,
    label_key: &'static str,
    icon: LineIcon,
    prompt: String,
}

struct TabActions<'a>(&'a str);

impl TabActions<'_> {
    fn list(self) -> Vec<TabAction> {
        let url = self.0.trim();
        if url.starts_with("https://") || url.starts_with("http://") {
            vec![
                TabAction {
                    id: "summarize-page",
                    label_key: "layout-tab-action-summarize-page",
                    icon: LineIcon::MessagesRound,
                    prompt: format!("Summarize the page at {url}"),
                },
                TabAction {
                    id: "extract-page",
                    label_key: "layout-tab-action-extract-page",
                    icon: LineIcon::List,
                    prompt: format!("Extract key facts and structured data from {url}"),
                },
                TabAction {
                    id: "inspect-page",
                    label_key: "layout-tab-action-inspect-page",
                    icon: LineIcon::Search,
                    prompt: format!("Inspect {url} for errors, layout issues, or broken behavior"),
                },
            ]
        } else if url.starts_with("file://") {
            vec![
                TabAction {
                    id: "explain-file",
                    label_key: "layout-tab-action-explain-file",
                    icon: LineIcon::MessagesRound,
                    prompt: format!("Explain the code in {url}"),
                },
                TabAction {
                    id: "review-file",
                    label_key: "layout-tab-action-review-file",
                    icon: LineIcon::ShieldCheck,
                    prompt: format!("Review {url} for bugs, edge cases, and improvements"),
                },
                TabAction {
                    id: "test-file",
                    label_key: "layout-tab-action-test-file",
                    icon: LineIcon::Check,
                    prompt: format!("Write targeted unit tests for {url}"),
                },
            ]
        } else if url.starts_with("vmux://terminal") {
            vec![
                TabAction {
                    id: "diagnose-terminal",
                    label_key: "layout-tab-action-diagnose-terminal",
                    icon: LineIcon::Terminal,
                    prompt: "Diagnose the latest output and errors in this terminal".to_string(),
                },
                TabAction {
                    id: "explain-command",
                    label_key: "layout-tab-action-explain-command",
                    icon: LineIcon::Search,
                    prompt: "Explain the last command and its output in this terminal".to_string(),
                },
            ]
        } else if url.starts_with("git://") {
            vec![
                TabAction {
                    id: "review-diff",
                    label_key: "layout-tab-action-review-diff",
                    icon: LineIcon::GitBranch,
                    prompt: "Review the current Git diff for regressions and edge cases"
                        .to_string(),
                },
                TabAction {
                    id: "commit-summary",
                    label_key: "layout-tab-action-commit-summary",
                    icon: LineIcon::List,
                    prompt: "Draft a concise commit message for the current changes".to_string(),
                },
            ]
        } else {
            vec![TabAction {
                id: "ask-tab",
                label_key: "layout-tab-action-ask-tab",
                icon: LineIcon::MessagesRound,
                prompt: if url.is_empty() {
                    "Help me with the current workspace".to_string()
                } else {
                    format!("Help me inspect and work on {url}")
                },
            }]
        }
    }
}

struct TabContextLabel<'a>(&'a str);

impl TabContextLabel<'_> {
    fn resolve(self) -> String {
        let trimmed = self.0.trim();
        if let Some(rest) = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
        {
            rest.split('/').next().unwrap_or(rest).to_string()
        } else if let Some(path) = trimmed.strip_prefix("file://") {
            path.rsplit('/')
                .find(|segment| !segment.is_empty())
                .unwrap_or("file")
                .to_string()
        } else if let Some(rest) = trimmed.strip_prefix("vmux://") {
            rest.split('/').next().unwrap_or(rest).to_string()
        } else {
            String::new()
        }
    }
}

struct SessionIdentity<'a>(
    Option<&'a ActiveSession>,
    Option<&'a ActiveWorkflowRunRow>,
    &'a str,
);

impl SessionIdentity<'_> {
    fn resolve(self) -> (String, String) {
        if let Some(session) = self.0 {
            let seed = match vmux_session::Route::parse(&session.page.url) {
                Some(vmux_session::Route::Session(id)) => id.0,
                _ => session.page.url.clone(),
            };
            let title = if session.page.title.trim().is_empty() {
                translate("layout-agent-workflows")
            } else {
                session.page.title.clone()
            };
            return (seed, title);
        }
        if let Some(vmux_session::Route::Session(id)) = vmux_session::Route::parse(self.2) {
            return (id.0, translate("layout-agent-workflows"));
        }
        if let Some(run) = self.1 {
            return (run.run_id.clone(), run.title.clone());
        }
        (
            "vmux-session".to_string(),
            translate("layout-agent-workflows"),
        )
    }
}

#[component]
pub(super) fn AgentWorkflowMenu(
    workflows: Vec<WorkflowRow>,
    active_workflow: Option<ActiveWorkflowRunRow>,
    active_session: Option<ActiveSession>,
    active_url: String,
) -> Element {
    let mut open = use_signal(|| false);
    let mut selected_id = use_signal(String::new);
    let mut enabled_tools = use_signal(BTreeSet::<String>::new);
    if workflows.is_empty()
        && active_workflow.is_none()
        && active_session.is_none()
        && active_url.trim().is_empty()
    {
        return rsx! {};
    }
    let (identicon_seed, session_title) = SessionIdentity(
        active_session.as_ref(),
        active_workflow.as_ref(),
        &active_url,
    )
    .resolve();
    let current = workflows
        .iter()
        .find(|item| item.id == selected_id())
        .or_else(|| workflows.first())
        .cloned();
    let is_running = active_workflow.is_some();
    let needs_approval = active_workflow
        .as_ref()
        .is_some_and(|run| run.awaiting_approval);
    let context_label = TabContextLabel(&active_url).resolve();
    let tab_actions = TabActions(&active_url).list();
    let trigger_class = if needs_approval {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md border border-warning/40 bg-warning/10 transition-colors hover:bg-warning/15"
    } else if is_running {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border/70 bg-foreground/[0.08] transition-colors hover:bg-foreground/[0.12]"
    } else if open() {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-foreground/[0.09] transition-colors"
    } else {
        "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors hover:bg-glass-hover"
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
                aria_label: "{session_title}",
                title: "{session_title}",
                class: "{trigger_class}",
                onclick: move |_| {
                    let next = !open();
                    if next && let Some(workflow) = current.as_ref() {
                        selected_id.set(workflow.id.clone());
                        enabled_tools.set(workflow.default_tools.iter().cloned().collect());
                    }
                    open.set(next);
                },
                IdentityOrb {
                    seed: identicon_seed.clone(),
                    alt: session_title.clone(),
                    class: "size-4 shrink-0".to_string(),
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
                        div { class: "flex min-w-0 items-center gap-2",
                            IdentityOrb {
                                seed: identicon_seed,
                                alt: session_title.clone(),
                                class: "size-4 shrink-0".to_string(),
                            }
                            span { class: "truncate text-xs font-semibold text-foreground",
                                "{session_title}"
                            }
                        }
                        if !context_label.is_empty() {
                            span { class: "inline-flex max-w-36 shrink-0 items-center gap-1 truncate rounded-md border border-border/60 bg-card/70 px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                                Favicon {
                                    favicon_url: String::new(),
                                    url: active_url.clone(),
                                    class: Some("size-3 shrink-0 rounded-xs object-contain".to_string()),
                                    globe_class: Some("size-3 shrink-0 text-muted-foreground".to_string()),
                                }
                                span { class: "truncate", "{context_label}" }
                            }
                        }
                    }
                    div { class: "flex max-h-96 flex-col gap-2 overflow-y-auto p-2",
                        if let Some(run) = active_workflow.clone() {
                            ActiveWorkflowCard { run, on_done: move |_| open.set(false) }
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
                                            on_done: move |_| open.set(false),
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
    }
}

#[component]
fn TabActionRow(action: TabAction, active_url: String, on_done: EventHandler<()>) -> Element {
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
fn ActiveWorkflowCard(run: ActiveWorkflowRunRow, on_done: EventHandler<()>) -> Element {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_actions_adapt_to_web_file_terminal_and_git_urls() {
        let web = TabActions("https://github.com/vmux-ai/vmux").list();
        assert_eq!(web.len(), 3);
        assert_eq!(web[0].id, "summarize-page");

        let file = TabActions("file:///work/main.rs").list();
        assert_eq!(file.len(), 3);
        assert_eq!(file[0].id, "explain-file");

        let term = TabActions("vmux://terminal/1").list();
        assert_eq!(term.len(), 2);
        assert_eq!(term[0].id, "diagnose-terminal");

        let git = TabActions("git:///work").list();
        assert_eq!(git.len(), 2);
        assert_eq!(git[0].id, "review-diff");
    }

    #[test]
    fn session_identity_prefers_active_session_id_seed() {
        let session = ActiveSession {
            page: crate::event::StackNode {
                id: 1,
                title: "ECS plugin layout".to_string(),
                url: "vmux://sessions/sess-42".to_string(),
                icon: vmux_api::PageIcon::None,
                bg_color: None,
                is_active: true,
                is_loading: false,
                needs_attention: false,
                done_unseen: false,
            },
            task: None,
            agent: None,
            project: None,
            boundary: None,
            pane_id: 1,
        };
        let (seed, title) = SessionIdentity(Some(&session), None, "https://example.com").resolve();
        assert_eq!(seed, "sess-42");
        assert_eq!(title, "ECS plugin layout");
    }
}
