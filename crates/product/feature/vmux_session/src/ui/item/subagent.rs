use dioxus::prelude::*;
use vmux_api::chat::{
    ChatSubagentState, ChatSubagentStatus, ChatSubagentSummary, ChatToolChild, ChatToolChildCall,
};
use vmux_ui::components::code::ShellCode;
use vmux_ui::i18n::translate;

use super::super::activity::ActivityIconView;
use super::block::NestedToolResult;
use super::tool::{ToolArguments, ToolExploration, ToolFiles};
use super::turn::{BlockIdentity, DisclosureIcon, ROW_SUMMARY};
use crate::activity::{ActivityIcon, ToolPresentation};

#[component]
pub(super) fn SubagentRow(subagent: ChatSubagentState, #[props(default)] active: bool) -> Element {
    let key = BlockIdentity::key(subagent.index);
    let disclosure = BlockIdentity::disclosure(subagent.index, "subagent");
    let status = SubagentStatusView(subagent.status);
    let status_label = status.label();
    let status_class = status.class();
    let title = if subagent.title.is_empty() {
        translate("agent-subagent")
    } else {
        subagent.title.clone()
    };
    let shimmer = if active || subagent.status == ChatSubagentStatus::Running {
        "chat-active-shimmer "
    } else {
        ""
    };
    let children = subagent.children.clone();
    rsx! {
        div { key: "{key}", class: "flex items-start gap-1.5 rounded-lg bg-foreground/[0.02] px-1.5 py-0.5 ring-1 ring-inset ring-foreground/10 transition-colors hover:bg-foreground/[0.04]",
            ActivityIconView { kind: ActivityIcon::Subagent }
            div { class: "min-w-0 flex-1",
                details { open: false, class: "disclosure text-xs text-muted-foreground", "data-vmux-disclosure-key": disclosure,
                    summary { class: "{ROW_SUMMARY} flex-wrap",
                        DisclosureIcon {}
                        span { class: "{shimmer}font-medium text-foreground/85", "{title}" }
                        span { class: "rounded-full px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wide {status_class}", "{status_label}" }
                    }
                    div { class: "mt-2 flex flex-wrap gap-1.5 text-[10px]",
                        span { class: "rounded-full bg-violet-500/10 px-2 py-0.5 font-semibold text-violet-700 dark:text-violet-300", "{subagent.provider}" }
                        if !subagent.activity.is_empty() {
                            span { class: "rounded-full bg-foreground/[0.055] px-2 py-0.5 text-foreground/60", "{subagent.activity}" }
                        }
                        if let Some(agent_name) = &subagent.agent_name {
                            span { class: "rounded-full bg-foreground/[0.055] px-2 py-0.5 text-foreground/60", "{agent_name}" }
                        }
                        if let Some(model) = &subagent.model {
                            span { class: "rounded-full bg-foreground/[0.055] px-2 py-0.5 font-mono text-foreground/60", "{model}" }
                        }
                        if let Some(effort) = &subagent.reasoning_effort {
                            span { class: "rounded-full bg-foreground/[0.055] px-2 py-0.5 text-foreground/60", "{effort}" }
                        }
                    }
                    if let Some(prompt) = &subagent.prompt {
                        div { class: "mt-2 rounded-lg bg-foreground/[0.025] p-2 text-xs leading-relaxed text-foreground/75 ring-1 ring-inset ring-foreground/10",
                            div { class: "mb-1 text-[10px] font-semibold uppercase tracking-wide text-muted-foreground/70", {translate("agent-prompt")} }
                            div { class: "whitespace-pre-wrap", "{prompt}" }
                        }
                    }
                    div { class: "mt-2 grid gap-1 text-[10px] text-muted-foreground/75",
                        if let Some(thread_id) = &subagent.thread_id {
                            div { span { class: "font-semibold", {format!("{} ", translate("agent-thread"))} } code { class: "font-mono", "{thread_id}" } }
                        }
                        if let Some(parent_thread_id) = &subagent.parent_thread_id {
                            div { span { class: "font-semibold", {format!("{} ", translate("agent-parent"))} } code { class: "font-mono", "{parent_thread_id}" } }
                        }
                        if !subagent.child_threads.is_empty() {
                            div { span { class: "font-semibold", {format!("{} ", translate("agent-children"))} } code { class: "break-all font-mono", "{subagent.child_threads}" } }
                        }
                        div { span { class: "font-semibold", {format!("{} ", translate("agent-call"))} } code { class: "font-mono", "{subagent.call_id}" } }
                    }
                    if !subagent.raw_input.is_empty() && subagent.raw_input != "{}" {
                        details { class: "disclosure mt-2 text-[11px] text-muted-foreground",
                            summary { class: ROW_SUMMARY,
                                DisclosureIcon {}
                                span { class: "font-medium", {translate("agent-raw-event")} }
                            }
                            pre { class: "agent-code-panel mt-1.5 max-h-56 overflow-auto whitespace-pre-wrap rounded-lg p-2 font-mono text-[11px] text-muted-foreground", "{subagent.raw_input}" }
                        }
                    }
                }
                if !children.is_empty() {
                    div { class: "mt-2 flex flex-col gap-1 rounded-lg bg-foreground/[0.025] px-2 py-1",
                        for child in children {
                            ToolChild { key: "{BlockIdentity::key(child.index())}", child }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ToolChild(child: ChatToolChild) -> Element {
    let anchor = BlockIdentity::anchor(child.index(), "child");
    rsx! { div { id: anchor, "data-vmux-scroll-anchor": "", {match child {
        ChatToolChild::Tool(call) => rsx! { ToolChildCall { call } },
        ChatToolChild::Subagent(subagent) => rsx! { SubagentChild { subagent } },
        ChatToolChild::Result {
            index,
            content,
            is_error,
        } => rsx! {
            NestedToolResult { result_key: index as usize, content, is_error }
        },
    }} } }
}

#[component]
pub(super) fn ToolChildCall(call: ChatToolChildCall) -> Element {
    let anchor = BlockIdentity::anchor(call.index, "tool");
    let disclosure = BlockIdentity::disclosure(call.index, "tool");
    let paths = call.file_paths();
    let edits = call.edited_paths();
    let command = if edits.is_empty() {
        call.command()
    } else {
        None
    };
    let exploration = command.as_ref().and_then(|command| command.exploration());
    let label = if !edits.is_empty() {
        ToolPresentation::for_call(
            vmux_api::chat::ChatToolKind::WriteFile,
            &call.fallback_label,
        )
        .label
    } else if let Some(steps) = &exploration {
        ToolPresentation::for_exploration(steps).label
    } else {
        ToolPresentation::for_call(call.kind, &call.fallback_label).label
    };
    rsx! {
        details { class: "disclosure text-xs text-muted-foreground", id: anchor, "data-vmux-scroll-anchor": "", "data-vmux-disclosure-key": disclosure,
            summary { class: "flex cursor-pointer select-none items-center gap-2 py-0.5 list-none [&::-webkit-details-marker]:hidden",
                DisclosureIcon {}
                span { class: "shrink-0 font-medium", "{label}" }
                ToolFiles { paths }
                if exploration.is_none() && let Some(command) = &command {
                    div { class: "min-w-0 flex-1 overflow-hidden",
                        ShellCode {
                            source: command.preview.clone(),
                            inline: true,
                            class: "block truncate".to_string(),
                        }
                    }
                }
            }
            if let Some(command) = command {
                div { class: "mt-1.5 max-h-56 overflow-auto rounded-lg bg-foreground/[0.035] px-2.5 py-2",
                    ShellCode { source: command.source }
                }
                ToolArguments { arguments: command.metadata }
            } else {
                div { class: "mt-1 text-[11px] font-medium text-foreground/45", "{call.name}" }
                ToolArguments { arguments: call.arguments }
            }
            if let Some(steps) = exploration { ToolExploration { steps } }
        }
    }
}

#[component]
fn SubagentChild(subagent: ChatSubagentSummary) -> Element {
    let disclosure = BlockIdentity::disclosure(subagent.index, "subagent");
    let status = SubagentStatusView(subagent.status);
    let status_label = status.label();
    let status_class = status.class();
    let title = if subagent.title.is_empty() {
        translate("agent-subagent")
    } else {
        subagent.title.clone()
    };
    rsx! {
        details { class: "disclosure text-xs text-muted-foreground", "data-vmux-disclosure-key": disclosure,
            summary { class: "flex cursor-pointer select-none flex-wrap items-center gap-2 py-0.5 list-none [&::-webkit-details-marker]:hidden",
                DisclosureIcon {}
                span { class: "font-medium", "{title}" }
                span { class: "rounded-full px-1.5 py-0.5 text-[9px] font-semibold uppercase tracking-wide {status_class}", "{status_label}" }
            }
            div { class: "mt-1 flex flex-wrap gap-1 text-[10px]",
                span { class: "rounded-full bg-violet-500/10 px-1.5 py-0.5 text-violet-700 dark:text-violet-300", "{subagent.provider}" }
                if let Some(agent_name) = &subagent.agent_name {
                    span { class: "rounded-full bg-foreground/[0.055] px-1.5 py-0.5", "{agent_name}" }
                }
            }
            if let Some(prompt) = &subagent.prompt {
                div { class: "mt-1.5 whitespace-pre-wrap rounded-lg bg-foreground/[0.025] p-2 text-[11px] leading-relaxed ring-1 ring-inset ring-foreground/10", "{prompt}" }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct SubagentStatusView(ChatSubagentStatus);

impl SubagentStatusView {
    fn label(self) -> String {
        match self.0 {
            ChatSubagentStatus::Running => translate("agent-status-running"),
            ChatSubagentStatus::Complete => translate("agent-status-done"),
            ChatSubagentStatus::Failed => translate("agent-status-failed"),
            ChatSubagentStatus::Pending => translate("agent-status-pending"),
        }
    }

    fn class(self) -> &'static str {
        match self.0 {
            ChatSubagentStatus::Running => "bg-violet-500/10 text-violet-700 dark:text-violet-300",
            ChatSubagentStatus::Complete => "bg-success/10 text-success",
            ChatSubagentStatus::Failed => "bg-red-500/10 text-red-700 dark:text-red-300",
            ChatSubagentStatus::Pending => "bg-amber-500/10 text-amber-700 dark:text-amber-300",
        }
    }
}
