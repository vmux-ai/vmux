use super::state::Chat;
use crate::event::{ApprovalDecision, ApprovalDetail};
use dioxus::prelude::*;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

pub(super) const APPROVAL_DECISIONS: [ApprovalDecision; 3] = [
    ApprovalDecision::Allow,
    ApprovalDecision::AllowAlways,
    ApprovalDecision::Deny,
];

#[component]
pub(super) fn ChatApprovalDock(chat: Chat) -> Element {
    if chat.installing() {
        return rsx! {};
    }
    let Some(approval) = chat.run.approval() else {
        return rsx! {};
    };
    rsx! {
        ApprovalPanel {
            tool: approval.name,
            details: approval.details,
            selected: Some(chat.approval_selection()),
            on_answer: move |decision| chat.answer_approval(approval.call_id.clone(), decision),
            on_hover: move |index| chat.point_at_approval(index),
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
    rsx! {
        div { class: "border-t border-border bg-background px-4 py-3",
            div { class: "mx-auto flex max-w-3xl flex-col gap-3",
                div { class: "min-w-0",
                    div { class: "text-sm font-medium text-foreground",
                        {translate_with(
                            "agent-allow-tool",
                            &[("tool", TranslationValue::String(&tool))],
                        )}
                    }
                    if !details.is_empty() {
                        div { class: "mt-2 max-h-40 overflow-auto border-y border-border",
                            for (i , detail) in details.iter().enumerate() {
                                div {
                                    key: "approval-detail-{i}",
                                    class: "grid grid-cols-[7rem_minmax(0,1fr)] items-start gap-3 border-b border-border px-3 py-2 last:border-b-0",
                                    span {
                                        class: "pt-0.5 font-mono text-[10px] font-medium uppercase tracking-wide text-muted-foreground/75",
                                        {match detail.label.as_str() {
                                            "Details" => translate("agent-details"),
                                            "Path" => translate("agent-path"),
                                            "Tool" => translate("agent-tool"),
                                            "Server" => translate("agent-server"),
                                            label => label.to_string(),
                                        }}
                                    }
                                    pre { class: "overflow-x-auto whitespace-pre-wrap break-words font-mono text-[11px] leading-relaxed text-muted-foreground", "{detail.value}" }
                                }
                            }
                        }
                    }
                }
                div { class: "flex flex-col gap-1.5",
                    for (index , decision) in APPROVAL_DECISIONS.into_iter().enumerate() {
                        button {
                            key: "approval-option-{index}",
                            onmouseenter: move |_| on_hover.call(index),
                            class: if selected == Some(index) { "flex items-center gap-3 rounded-xl bg-foreground/[0.08] px-3 py-2 text-left text-sm font-medium text-foreground ring-1 ring-inset ring-foreground/20 transition-colors duration-150" } else { "flex items-center gap-3 rounded-xl bg-transparent px-3 py-2 text-left text-sm text-foreground/80 ring-1 ring-inset ring-border transition-colors duration-150 hover:bg-foreground/[0.04] hover:text-foreground" },
                            onclick: move |_| on_answer.call(decision),
                            span { class: "flex h-5 w-5 shrink-0 items-center justify-center rounded-md border border-border font-mono text-[10px] tabular-nums text-muted-foreground", "{index + 1}" }
                            span {
                                class: "min-w-0 flex-1",
                                {match decision {
                                    ApprovalDecision::Allow => translate("agent-allow"),
                                    ApprovalDecision::AllowAlways => translate("agent-allow-always"),
                                    ApprovalDecision::Deny => translate("agent-deny"),
                                }}
                            }
                        }
                    }
                    if selected.is_some() {
                        div { class: "mt-1 font-mono text-[11px] text-muted-foreground", {translate("agent-choice-help").replace("1–9", "1–3")} }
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
    let options = chat.run.choice_options();
    if options.is_empty() {
        return rsx! {};
    }
    let question = chat.run.choice_question();
    rsx! {
        div { class: "border-l border-border py-2 pl-3.5",
            div { class: "mb-2.5 text-sm font-medium text-foreground", "{question}" }
            div { class: "flex flex-col gap-1.5",
                for (index , option) in options.into_iter().enumerate() {
                    button {
                        key: "choice-{index}",
                        id: "agent-choice-item-{index}",
                        onmouseenter: move |_| chat.point_at_choice(index),
                        class: if index == chat.list_selection() { "flex items-center gap-3 rounded-xl bg-foreground/[0.08] px-3 py-2 text-left text-sm font-medium text-foreground ring-1 ring-inset ring-foreground/20 transition-colors duration-150" } else { "flex items-center gap-3 rounded-xl bg-transparent px-3 py-2 text-left text-sm text-foreground/80 ring-1 ring-inset ring-border transition-colors duration-150 hover:bg-foreground/[0.04] hover:text-foreground" },
                        onclick: move |_| chat.choose_list(index),
                        span { class: "flex h-5 w-5 shrink-0 items-center justify-center rounded-md border border-border font-mono text-[10px] tabular-nums text-muted-foreground", "{index + 1}" }
                        span { class: "min-w-0 flex-1", "{option}" }
                    }
                }
            }
            div { class: "mt-2 font-mono text-[11px] text-muted-foreground", {translate("agent-choice-help")} }
        }
    }
}
