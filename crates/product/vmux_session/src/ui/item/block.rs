use std::cell::RefCell;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dioxus::prelude::*;
use vmux_api::chat::{ChatDiffLineKind, ChatPlanStatus, ChatTurnRow};
use vmux_api::protocol::{AgentDelegationEnvelope, AgentPromptEnvelope};
use vmux_markdown::{HtmlRenderer, RichHtml};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::super::activity::{ActivityIconView, FileActivityIcon};
use super::subagent::SubagentRow;
use super::tool::{FinishedToolCalls, ToolCall};
use super::turn::{BlockIdentity, DisclosureIcon, ROW_SUMMARY};
use crate::activity::ActivityIcon;

#[component]
pub fn TurnBlock(
    row: ChatTurnRow,
    #[props(default)] identity: String,
    #[props(default)] turn_index: usize,
    #[props(default)] streaming: bool,
    #[props(default)] active: bool,
    #[props(default)] expanded: bool,
) -> Element {
    let key = u32::from(&row);
    let block_identity = try_consume_context::<BlockIdentity>();
    let source = block_identity.and_then(|id| {
        id.0.read()
            .get(key as usize)
            .filter(|id| !id.is_empty())
            .cloned()
    });
    let stable = source.clone().unwrap_or_else(|| key.to_string());
    let shimmer = if active { "chat-active-shimmer " } else { "" };
    match row {
        ChatTurnRow::Text { text, .. } => {
            rsx! {
                div { key: "{stable}", id: "chat-response-{turn_index}-{key}",
                    StreamingMarkdown { text, streaming }
                }
            }
        }
        ChatTurnRow::Thinking { text, .. } => {
            let disclosure = source
                .map(|id| format!("{id}:thinking"))
                .unwrap_or_default();
            rsx! {
            div { key: "{stable}", class: "agent-row-hover flex items-start gap-1.5 rounded-lg px-1.5 py-0.5 transition-colors",
                ActivityIconView { kind: ActivityIcon::Thinking }
                details { open: false, class: "disclosure min-w-0 flex-1 text-xs text-muted-foreground", "data-vmux-disclosure-key": disclosure,
                    summary { class: ROW_SUMMARY,
                        DisclosureIcon {}
                        span { class: "{shimmer}font-medium", {translate("agent-thinking")} }
                    }
                    div { class: "mt-1.5 whitespace-pre-wrap border-l border-foreground/15 pl-2.5 text-xs leading-relaxed", "{text}" }
                }
            }
            }
        }
        ChatTurnRow::Tool(call) => rsx! { ToolCall { call, active } },
        ChatTurnRow::FinishedTools { calls, .. } => {
            rsx! { FinishedToolCalls { calls, open: expanded, active, identity } }
        }
        ChatTurnRow::Subagent(subagent) => rsx! { SubagentRow { subagent, active } },
        ChatTurnRow::Plan { steps, .. } => {
            let n = steps.len();
            let disclosure = source.map(|id| format!("{id}:plan")).unwrap_or_default();
            rsx! {
                div { key: "{stable}", class: "flex items-start gap-1.5 rounded-lg px-1.5 py-0.5 transition-colors hover:bg-foreground/[0.025]",
                    ActivityIconView { kind: ActivityIcon::Plan }
                    details { open: false, class: "disclosure min-w-0 flex-1 text-xs text-muted-foreground", "data-vmux-disclosure-key": disclosure,
                        summary { class: ROW_SUMMARY,
                            DisclosureIcon {}
                            span { class: "{shimmer}font-medium text-foreground/80", {translate("agent-plan")} }
                            span {
                                class: "text-xs text-muted-foreground",
                                {translate_with(
                                    "agent-tasks",
                                    &[("count", TranslationValue::Number(n as i64))],
                                )}
                            }
                        }
                        ul { class: "mt-1.5 flex flex-col gap-1 border-l border-foreground/15 pl-2.5",
                            for (i , step) in steps.iter().enumerate() {
                                li { key: "{i}", class: "flex items-start gap-1.5 text-xs",
                                    span {
                                        class: match step.status {
                                            ChatPlanStatus::Complete => "mt-px text-success",
                                            ChatPlanStatus::Active => "mt-px text-warning",
                                            ChatPlanStatus::Pending => "mt-px text-muted-foreground",
                                        },
                                        {match step.status {
                                            ChatPlanStatus::Complete => "✓",
                                            ChatPlanStatus::Active => "◐",
                                            ChatPlanStatus::Pending => "○",
                                        }}
                                    }
                                    span {
                                        class: match step.status {
                                            ChatPlanStatus::Complete => "text-muted-foreground line-through",
                                            ChatPlanStatus::Active => "text-foreground",
                                            ChatPlanStatus::Pending => "text-muted-foreground",
                                        },
                                        "{step.content}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        ChatTurnRow::Diff(diff) => {
            let disclosure = source.map(|id| format!("{id}:diff")).unwrap_or_default();
            rsx! {
                div { key: "{stable}", class: "flex items-start gap-1.5 rounded-lg px-1.5 py-0.5 transition-colors hover:bg-foreground/[0.025]",
                    FileActivityIcon { path: diff.path.clone(), write: true }
                    details { class: "disclosure min-w-0 flex-1 text-xs text-muted-foreground", "data-vmux-disclosure-key": disclosure,
                        summary { class: ROW_SUMMARY,
                            DisclosureIcon {}
                            span { class: "font-medium", {format!("{} ", translate("agent-edited"))} }
                            code { class: "truncate font-mono text-xs text-foreground/70", "{diff.name}" }
                        }
                        div { class: "mt-1.5 overflow-hidden rounded-lg ring-1 ring-inset ring-foreground/10",
                            div { class: "overflow-x-auto bg-foreground/[0.02] py-1 font-mono text-[11px] leading-relaxed",
                                for (i , line) in diff.lines.iter().enumerate() {
                                    div {
                                        key: "{i}",
                                        class: match line.kind {
                                            ChatDiffLineKind::Removed => "px-3 bg-red-500/10 text-red-300",
                                            ChatDiffLineKind::Added => "px-3 bg-success/10 text-success",
                                        },
                                        {format!(
                                            "{} {}",
                                            match line.kind {
                                                ChatDiffLineKind::Removed => "-",
                                                ChatDiffLineKind::Added => "+",
                                            },
                                            line.text
                                        )}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        ChatTurnRow::ToolResult {
            content, is_error, ..
        } => rsx! {
            StandaloneToolResult { result_key: key as usize, content, is_error }
        },
        ChatTurnRow::Reconnect { attempt, total, .. } => rsx! {
            div { key: "{stable}", class: "flex items-center gap-1.5 rounded-lg px-1.5 py-0.5 text-xs text-muted-foreground transition-colors hover:bg-foreground/[0.025]",
                ActivityIconView { kind: ActivityIcon::Reconnect }
                span {
                    class: "chat-active-shimmer font-medium tabular-nums",
                    {translate_with(
                        "agent-reconnecting",
                        &[
                            ("attempt", TranslationValue::Number(attempt as i64)),
                            ("total", TranslationValue::Number(total as i64)),
                        ],
                    )}
                }
            }
        },
    }
}

#[component]
pub(super) fn NestedToolResult(result_key: usize, content: String, is_error: bool) -> Element {
    let block_identity = try_consume_context::<BlockIdentity>();
    let source = block_identity.and_then(|id| {
        id.0.read()
            .get(result_key)
            .filter(|id| !id.is_empty())
            .cloned()
    });
    let key = source.clone().unwrap_or_else(|| result_key.to_string());
    let anchor = format!("chat-result-{}", URL_SAFE_NO_PAD.encode(&key));
    let disclosure = source.map(|id| format!("{id}:result")).unwrap_or_default();
    let content = content.as_str();
    let preview = OutputPreview::from(content);
    let tone = if is_error {
        "text-red-500"
    } else {
        "text-foreground/70"
    };
    let panel = if is_error {
        "bg-red-500/[0.045]"
    } else {
        "bg-foreground/[0.03]"
    };
    let label = if is_error {
        translate("common-error")
    } else {
        translate("common-output")
    };
    rsx! {
        details { key: "{key}", id: anchor, "data-vmux-scroll-anchor": "", "data-vmux-disclosure-key": disclosure, class: "disclosure group/output rounded-lg px-0 py-1 text-xs {tone} {panel}",
            summary { class: "flex cursor-pointer select-none items-center gap-2 list-none [&::-webkit-details-marker]:hidden",
                DisclosureIcon {}
                span { class: "font-medium", "{label}" }
                span { class: "min-w-0 flex-1 truncate font-mono text-[11px] text-muted-foreground group-open/output:hidden", "{preview.0}" }
            }
            pre { class: "mt-1.5 max-h-72 overflow-auto whitespace-pre-wrap px-0.5 pb-1 font-mono text-[11px] leading-relaxed text-muted-foreground", "{content}" }
        }
    }
}

#[component]
pub(super) fn StandaloneToolResult(result_key: usize, content: String, is_error: bool) -> Element {
    let block_identity = try_consume_context::<BlockIdentity>();
    let source = block_identity.and_then(|id| {
        id.0.read()
            .get(result_key)
            .filter(|id| !id.is_empty())
            .cloned()
    });
    let key = source.clone().unwrap_or_else(|| result_key.to_string());
    let anchor = format!("chat-result-{}", URL_SAFE_NO_PAD.encode(&key));
    let disclosure = source.map(|id| format!("{id}:result")).unwrap_or_default();
    let content = content.as_str();
    let incoming = if is_error {
        None
    } else {
        Option::<&str>::from(AgentDelegationEnvelope(content))
    };
    let content = match incoming {
        Some(input) => Option::<&str>::from(AgentPromptEnvelope(input)).unwrap_or(input),
        None => content,
    };
    let preview = OutputPreview::from(content);
    let tone = if is_error {
        "text-red-500"
    } else {
        "text-foreground/70"
    };
    let panel = if is_error {
        "bg-red-500/[0.045]"
    } else {
        "bg-foreground/[0.03]"
    };
    let row = if is_error {
        "hover:bg-red-500/[0.035]"
    } else {
        "hover:bg-foreground/[0.025]"
    };
    let label = if is_error {
        translate("common-error")
    } else if incoming.is_some() {
        translate("agent-incoming-message")
    } else {
        translate("common-output")
    };
    let icon = if is_error {
        ActivityIcon::Error
    } else {
        ActivityIcon::Output
    };
    rsx! {
        div { key: "{key}", class: "flex items-start gap-1.5 rounded-lg px-1.5 py-0.5 transition-colors {row}",
            if incoming.is_some() {
                span { class: "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center text-muted-foreground/70", aria_hidden: "true",
                    LineIconView { icon: LineIcon::MessagesRound, class: "h-3.5 w-3.5" }
                }
            } else {
                ActivityIconView { kind: icon }
            }
            details { class: "disclosure group/output min-w-0 flex-1 rounded-lg px-0 py-0.5 text-xs {tone} {panel}", id: anchor, "data-vmux-scroll-anchor": "", "data-vmux-disclosure-key": disclosure,
                summary { class: "flex cursor-pointer select-none items-center gap-2 list-none [&::-webkit-details-marker]:hidden",
                    DisclosureIcon {}
                    span { class: "font-medium", "{label}" }
                    span { class: "min-w-0 flex-1 truncate font-mono text-[11px] text-muted-foreground group-open/output:hidden", "{preview.0}" }
                }
                pre { class: "mt-1.5 max-h-72 overflow-auto whitespace-pre-wrap px-0.5 pb-1 font-mono text-[11px] leading-relaxed text-muted-foreground", "{content}" }
            }
        }
    }
}

pub(super) struct OutputPreview(pub(super) String);

impl From<&str> for OutputPreview {
    fn from(content: &str) -> Self {
        let mut body = content.trim();
        if (body.starts_with("Script completed") || body.starts_with("Script running"))
            && let Some((_, output)) = body.split_once("\nOutput:\n")
        {
            body = output.trim();
        } else if let Some(output) = body.strip_prefix("Script completed\n\n") {
            body = output.trim();
        }
        let parsed = serde_json::from_str(body).ok();
        let source = match parsed.as_ref() {
            Some(serde_json::Value::Object(value))
                if value.contains_key("exit_code") || value.contains_key("chunk_id") =>
            {
                value
                    .get("output")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(body)
            }
            _ => body,
        };
        for line in source.lines() {
            let line = line.trim();
            if !line.is_empty() {
                return Self(line.to_string());
            }
        }
        Self(String::new())
    }
}

const CHAT_MD_CLASS: &str = "chat-md px-0.5 text-sm text-foreground/95 leading-[1.6] break-words \
    [&>*:first-child]:mt-0 [&>*:last-child]:mb-0 \
    [&_:is(h1,h2,h3,h4)]:font-semibold [&_:is(h1,h2,h3,h4)]:leading-[1.3] \
    [&_:is(h1,h2,h3,h4)]:[margin:0.9em_0_0.35em] \
    [&_h1]:text-[1.35em] [&_h2]:text-[1.2em] [&_h3]:text-[1.05em] [&_h4]:text-[1em] \
    [&_p]:my-[0.5em] \
    [&_:is(ul,ol)]:pl-[1.4em] [&_:not(li)>:is(ul,ol)]:my-[0.4em] [&_li>:is(ul,ol)]:my-[0.15em] \
    [&_ul]:list-disc [&_ol]:list-decimal [&_li]:my-[0.15em] \
    [&_strong]:font-semibold [&_em]:italic \
    [&_a]:text-[color-mix(in_srgb,var(--agent-accent)_82%,currentColor)] \
    [&_a]:decoration-[color-mix(in_srgb,var(--agent-accent)_45%,transparent)] \
    [&_a]:underline-offset-[0.16em] \
    [&_:not(pre)>code]:font-mono [&_:not(pre)>code]:text-[0.88em] \
    [&_:not(pre)>code]:bg-foreground/[0.055] \
    [&_:not(pre)>code]:[padding:0.1em_0.35em] [&_:not(pre)>code]:rounded-[0.4em] \
    [&_pre]:bg-[#14161a] [&_pre]:text-[#f0f3f7] [&_pre]:ring-1 [&_pre]:ring-inset [&_pre]:ring-white/10 \
    dark:[&_pre]:bg-[#111317] dark:[&_pre]:ring-border \
    [&_pre]:[padding:0.75em_0.95em] [&_pre]:rounded-[0.7em] [&_pre]:overflow-x-auto \
    [&_pre]:my-[0.6em] [&_pre]:font-mono [&_pre_code]:text-[0.85em] [&_pre_code]:text-[#f0f3f7] \
    [&_blockquote]:border-l-2 \
    [&_blockquote]:border-l-[color-mix(in_srgb,var(--agent-accent)_48%,transparent)] \
    [&_blockquote]:pl-[0.8em] [&_blockquote]:my-[0.5em] [&_blockquote]:opacity-85 \
    [&_hr]:border-0 [&_hr]:border-t [&_hr]:border-t-[rgba(127,127,127,0.25)] [&_hr]:my-[0.9em] \
    [&_table]:border-collapse [&_table]:my-[0.5em] [&_table]:text-[0.95em] \
    [&_:is(th,td)]:border [&_:is(th,td)]:border-[rgba(127,127,127,0.3)] \
    [&_:is(th,td)]:[padding:0.3em_0.6em] [&_:is(th,td)]:text-left";

#[component]
pub(super) fn StreamingMarkdown(text: String, streaming: bool) -> Element {
    let previous = use_hook(|| RefCell::new(text.clone()));
    let copy_label = translate("agent-copy");
    let map_title = translate("knowledge-map-title");
    let map_open = translate("knowledge-map-open");
    let previous_text = streaming.then(|| previous.borrow().clone());
    let streaming_previous = previous_text.as_deref().filter(|prev| {
        String::from(HtmlRenderer {
            source: &text,
            previous: None,
            plain_text: true,
        })
        .len()
            > String::from(HtmlRenderer {
                source: prev,
                previous: None,
                plain_text: true,
            })
            .len()
    });
    let html = String::from(RichHtml {
        source: &text,
        previous: streaming_previous,
        copy_label: &copy_label,
        app_scheme: "vmux",
        map_title: &map_title,
        map_open_label: &map_open,
    });
    previous.replace(text);
    rsx! {
        div {
            class: CHAT_MD_CLASS,
            dangerous_inner_html: html,
        }
    }
}
