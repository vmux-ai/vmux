use super::state::Chat;
use crate::event::{
    ApprovalDecision, ApprovalDetail, ChatApproval, ChatListChooseRequest, ChatListKind,
    ChatListSelectionChanged,
};
use dioxus::prelude::*;
use vmux_ui::components::choice::ChoiceOptions;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

pub(super) const APPROVAL_DECISIONS: [ApprovalDecision; 3] = [
    ApprovalDecision::Allow,
    ApprovalDecision::AllowAlways,
    ApprovalDecision::Deny,
];

#[component]
pub(super) fn ChatApprovalDock(chat: Chat) -> Element {
    let snapshot = chat.snapshot.value.read();
    if snapshot.installing || snapshot.status != "awaiting" {
        return rsx! {};
    }
    let Some(approval) = snapshot.approval.clone() else {
        return rsx! {};
    };
    drop(snapshot);
    let selected = match *chat.selection.read() {
        Some(selection) if selection.kind == ChatListKind::Approval => selection.index as usize,
        _ => 0,
    };
    rsx! {
        ApprovalPanel {
            tool: approval.name,
            details: approval.details,
            selected: Some(selected),
            on_answer: move |decision| {
                let _ = send(&ChatApproval {
                    call_id: approval.call_id.clone(),
                    decision,
                });
            },
            on_hover: move |index| {
                let _ = send(&ChatListSelectionChanged {
                    index: index as u32,
                });
            },
        }
    }
}

#[component]
pub fn ApprovalPanel(
    tool: String,
    details: Vec<ApprovalDetail>,
    #[props(default)] selected: Option<usize>,
    on_answer: EventHandler<ApprovalDecision>,
    on_hover: EventHandler<usize>,
) -> Element {
    let preview = details
        .first()
        .and_then(|detail| detail.value.lines().find(|line| !line.trim().is_empty()))
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    rsx! {
        div { class: "group/approval border-t border-border bg-card/85 px-4 py-2.5 backdrop-blur-sm",
            div { class: "mx-auto flex max-w-3xl flex-col gap-2",
                div { class: "min-w-0",
                    if details.is_empty() {
                        div { class: "text-xs font-medium text-foreground",
                            {translate_with(
                                "agent-allow-tool",
                                &[("tool", TranslationValue::String(&tool))],
                            )}
                        }
                    } else {
                        details { class: "disclosure group/detail",
                            summary { class: "flex cursor-pointer select-none items-center gap-2 list-none [&::-webkit-details-marker]:hidden",
                                span { class: "shrink-0 text-xs font-medium text-foreground",
                                    {translate_with(
                                        "agent-allow-tool",
                                        &[("tool", TranslationValue::String(&tool))],
                                    )}
                                }
                                if !preview.is_empty() {
                                    code { class: "min-w-0 flex-1 truncate rounded bg-foreground/[0.05] px-1.5 py-0.5 font-mono text-[11px] text-muted-foreground group-open/detail:hidden",
                                        "{preview}"
                                    }
                                }
                            }
                            div { class: "mt-2 max-h-36 overflow-auto rounded-lg border border-border bg-background/70",
                                for (i , detail) in details.iter().enumerate() {
                                    div {
                                        key: "approval-detail-{i}",
                                        class: "grid grid-cols-[6rem_minmax(0,1fr)] items-start gap-2.5 border-b border-border px-2.5 py-1.5 last:border-b-0",
                                        span {
                                            class: "pt-0.5 font-mono text-[10px] font-medium uppercase tracking-wide text-muted-foreground",
                                            {match detail.label.as_str() {
                                                "Details" => translate("agent-details"),
                                                "Path" => translate("agent-path"),
                                                "Tool" => translate("agent-tool"),
                                                "Server" => translate("agent-server"),
                                                label => label.to_string(),
                                            }}
                                        }
                                        pre { class: "overflow-x-auto whitespace-pre-wrap break-words font-mono text-[11px] leading-relaxed text-foreground/85", "{detail.value}" }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "flex flex-wrap items-center gap-1.5",
                    for (index , decision) in APPROVAL_DECISIONS.into_iter().enumerate() {
                        button {
                            key: "approval-option-{index}",
                            r#type: "button",
                            onmouseenter: move |_| on_hover.call(index),
                            class: if selected == Some(index) {
                                "inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-lg bg-foreground/[0.1] px-2.5 text-xs font-medium text-foreground ring-1 ring-inset ring-foreground/25 transition-colors duration-150"
                            } else {
                                "inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-lg bg-transparent px-2.5 text-xs text-muted-foreground ring-1 ring-inset ring-border transition-colors duration-150 hover:bg-foreground/[0.05] hover:text-foreground"
                            },
                            onclick: move |_| on_answer.call(decision),
                            span { class: "flex h-4 w-4 shrink-0 items-center justify-center rounded border border-border/80 font-mono text-[9px] tabular-nums text-muted-foreground opacity-0 transition-opacity group-hover/approval:opacity-100 group-focus-within/approval:opacity-100", "{index + 1}" }
                            span {
                                {match decision {
                                    ApprovalDecision::Allow => translate("agent-allow"),
                                    ApprovalDecision::AllowAlways => translate("agent-allow-always"),
                                    ApprovalDecision::Deny => translate("agent-deny"),
                                }}
                            }
                        }
                    }
                    if selected.is_some() {
                        span { class: "ml-auto font-mono text-[10px] text-muted-foreground opacity-0 transition-opacity group-hover/approval:opacity-100 group-focus-within/approval:opacity-100",
                            {translate("agent-choice-help").replace("1–9", "1–3")}
                        }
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
    fn deny_is_the_last_approval_choice() {
        assert_eq!(
            APPROVAL_DECISIONS,
            [
                ApprovalDecision::Allow,
                ApprovalDecision::AllowAlways,
                ApprovalDecision::Deny,
            ]
        );
    }
}

#[component]
pub(super) fn ChoiceList(chat: Chat) -> Element {
    let (question, options) = {
        let snapshot = chat.snapshot.value.read();
        (
            snapshot.choice_question.clone(),
            snapshot.choice_options.clone(),
        )
    };
    if options.is_empty() {
        return rsx! {};
    }
    rsx! {
        ChoiceOptions {
            id_prefix: Some("agent-choice-item".to_string()),
            question: Some(question),
            options,
            selected: (chat.list_selection)(),
            on_select: move |index| {
                let _ = send(&ChatListChooseRequest {
                    index: index as u32,
                });
            },
            on_hover: move |index| {
                let _ = send(&ChatListSelectionChanged {
                    index: index as u32,
                });
            },
        }
    }
}
