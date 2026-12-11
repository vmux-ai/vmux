#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationDiffSide, AnnotationStatus, AnnotationUiState,
};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::textarea::Textarea;
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::review::{
    GitReviewDraftAddRequest, GitReviewDraftClearRequest, GitReviewDraftRemoveRequest,
    GitReviewSubmitRequest, GitReviewToggleRequest, GitReviewUiState,
};

const REVIEW_EVENTS: [(&str, &str); 3] = [
    ("COMMENT", "git-review-event-comment"),
    ("APPROVE", "git-review-event-approve"),
    ("REQUEST_CHANGES", "git-review-event-request-changes"),
];

#[component]
pub(super) fn GitReviewToggleButton() -> Element {
    let review = use_ui_state::<GitReviewUiState>().state;
    let state = review.read();
    let count = state.comments.len();
    let open = state.open;
    rsx! {
        Button {
            variant: if open { ButtonVariant::Primary } else { ButtonVariant::Secondary },
            size: ButtonSize::Xs,
            onclick: move |_| {
                let _ = send(&GitReviewToggleRequest);
            },
            LineIconView { icon: LineIcon::GitPullRequest, class: "size-3" }
            span { {translate("git-review-title")} }
            if count > 0 {
                Badge { "{count}" }
            }
        }
    }
}

#[component]
pub(super) fn GitReviewDrawer(repo_root: String, default_path: String) -> Element {
    let review = use_ui_state::<GitReviewUiState>().state;
    let state = review.read().clone();
    let annotations_state = use_ui_state::<AnnotationUiState>().state;
    let normalized_repo = repo_root.trim_end_matches('/');
    let diff_annotations: Vec<(String, u32, String, String)> = annotations_state
        .read()
        .items
        .iter()
        .filter(|item| item.status != AnnotationStatus::Resolved)
        .filter_map(|item| match &item.anchor {
            AnnotationAnchor::DiffLine {
                repo_root: ann_repo,
                file_path,
                side,
                start_line,
                ..
            } if !file_path.is_empty()
                && *start_line > 0
                && (normalized_repo.is_empty()
                    || ann_repo.is_empty()
                    || ann_repo.trim_end_matches('/') == normalized_repo) =>
            {
                let side_str = match side {
                    AnnotationDiffSide::Left => "LEFT",
                    AnnotationDiffSide::Right => "RIGHT",
                };
                Some((
                    file_path.clone(),
                    *start_line,
                    side_str.to_string(),
                    item.body.clone(),
                ))
            }
            _ => None,
        })
        .collect();
    let importable_count = diff_annotations.len();
    let mut path_input = use_signal(String::new);
    let mut line_input = use_signal(|| "1".to_string());
    let mut side_input = use_signal(|| "RIGHT".to_string());
    let mut body_input = use_signal(String::new);
    let mut pr_input = use_signal(|| state.pr_number.clone());
    let mut event_input = use_signal(|| {
        if state.event.is_empty() {
            "COMMENT".to_string()
        } else {
            state.event.clone()
        }
    });
    let mut summary_input = use_signal(|| state.summary.clone());
    use_effect(move || {
        let current = review.read();
        if !current.submitting && !current.status.is_empty() && current.summary.is_empty() {
            summary_input.set(String::new());
        }
    });

    if !state.open {
        return rsx! {};
    }

    let effective_path = if path_input.read().trim().is_empty() {
        default_path.clone()
    } else {
        path_input.read().clone()
    };
    let parsed_line = line_input.read().trim().parse::<u32>().unwrap_or(0);
    let can_add = !effective_path.trim().is_empty()
        && parsed_line > 0
        && !body_input.read().trim().is_empty();
    let can_submit = !state.submitting
        && !pr_input.read().trim().is_empty()
        && (!summary_input.read().trim().is_empty()
            || !state.comments.is_empty()
            || event_input.read().as_str() == "APPROVE");

    rsx! {
        aside {
            class: "flex h-full w-80 shrink-0 flex-col border-l border-border bg-surface-elevated text-foreground sm:w-96",
            onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
            div { class: "flex items-center justify-between gap-2 border-b border-border px-3 py-2",
                div { class: "flex items-center gap-1.5",
                    LineIconView { icon: LineIcon::GitPullRequest, class: "size-3.5 text-muted-foreground" }
                    span { class: "text-xs font-semibold", {translate("git-review-title")} }
                    if !state.comments.is_empty() {
                        Badge { "{state.comments.len()}" }
                    }
                }
                div { class: "flex items-center gap-1",
                    if importable_count > 0 {
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                for (path, line, side, body) in &diff_annotations {
                                    let _ = send(&GitReviewDraftAddRequest {
                                        path: path.clone(),
                                        line: *line,
                                        side: side.clone(),
                                        body: body.clone(),
                                    });
                                }
                            },
                            LineIconView { icon: LineIcon::Plus, class: "size-3" }
                            "{translate(\"annotate-title\")} ({importable_count})"
                        }
                    }
                    if !state.comments.is_empty() {
                        Button {
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                let _ = send(&GitReviewDraftClearRequest);
                            },
                            {translate("git-review-clear")}
                        }
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&GitReviewToggleRequest);
                        },
                        "×"
                    }
                }
            }
            div { class: "flex flex-col gap-2 border-b border-border p-3",
                Input {
                    value: effective_path.clone(),
                    size: InputSize::Sm,
                    placeholder: translate("git-review-path-placeholder"),
                    oninput: move |event: FormEvent| path_input.set(event.value()),
                }
                div { class: "flex items-center gap-2",
                    Input {
                        value: line_input(),
                        size: InputSize::Sm,
                        placeholder: translate("git-review-line-placeholder"),
                        oninput: move |event: FormEvent| line_input.set(event.value()),
                    }
                    Button {
                        variant: if side_input() == "RIGHT" { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                        size: ButtonSize::Xs,
                        onclick: move |_| side_input.set("RIGHT".to_string()),
                        "RIGHT"
                    }
                    Button {
                        variant: if side_input() == "LEFT" { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                        size: ButtonSize::Xs,
                        onclick: move |_| side_input.set("LEFT".to_string()),
                        "LEFT"
                    }
                }
                Textarea {
                    value: body_input(),
                    rows: 3,
                    placeholder: translate("git-review-comment-placeholder"),
                    oninput: move |event: FormEvent| body_input.set(event.value()),
                }
                Button {
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    disabled: !can_add,
                    onclick: move |_| {
                        let _ = send(&GitReviewDraftAddRequest {
                            path: effective_path.trim().to_string(),
                            line: parsed_line,
                            side: side_input.read().clone(),
                            body: body_input.read().trim().to_string(),
                        });
                        body_input.set(String::new());
                    },
                    {translate("git-review-add-comment")}
                }
            }
            div { class: "min-h-0 flex-1 overflow-y-auto p-3",
                if state.comments.is_empty() {
                    div { class: "py-4 text-center text-xs text-muted-foreground",
                        {translate("git-review-empty")}
                    }
                } else {
                    div { class: "flex flex-col gap-2",
                        for comment in state.comments.iter() {
                            {
                                let comment_id = comment.id;
                                rsx! {
                                    div {
                                        key: "{comment_id}",
                                        class: "rounded-md border border-border bg-card p-2 text-xs",
                                        div { class: "flex items-center justify-between gap-2",
                                            span { class: "truncate font-mono text-ui-xs text-muted-foreground",
                                                "{comment.path}:{comment.line} ({comment.side})"
                                            }
                                            Button {
                                                variant: ButtonVariant::Ghost,
                                                size: ButtonSize::Xs,
                                                onclick: move |_| {
                                                    let _ = send(&GitReviewDraftRemoveRequest { id: comment_id });
                                                },
                                                "×"
                                            }
                                        }
                                        p { class: "mt-1 whitespace-pre-wrap text-foreground", "{comment.body}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "flex flex-col gap-2 border-t border-border p-3",
                Input {
                    value: pr_input(),
                    size: InputSize::Sm,
                    placeholder: translate("git-review-pr-placeholder"),
                    oninput: move |event: FormEvent| pr_input.set(event.value()),
                }
                div { class: "flex flex-wrap gap-1",
                    for (code, label_key) in REVIEW_EVENTS {
                        {
                            let selected = event_input() == code;
                            let code_owned = code.to_string();
                            rsx! {
                                Button {
                                    key: "{code}",
                                    variant: if selected { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| event_input.set(code_owned.clone()),
                                    {translate(label_key)}
                                }
                            }
                        }
                    }
                }
                Textarea {
                    value: summary_input(),
                    rows: 2,
                    placeholder: translate("git-review-summary-placeholder"),
                    oninput: move |event: FormEvent| summary_input.set(event.value()),
                }
                if !state.error.is_empty() {
                    div { class: "text-xs text-destructive", "{state.error}" }
                } else if !state.status.is_empty() {
                    div { class: "text-xs text-success", "{state.status}" }
                }
                Button {
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    disabled: !can_submit,
                    onclick: move |_| {
                        let _ = send(&GitReviewSubmitRequest {
                            repo_root: repo_root.clone(),
                            pr_number: pr_input.read().clone(),
                            event: event_input.read().clone(),
                            summary: summary_input.read().clone(),
                        });
                    },
                    {translate("git-review-submit")}
                }
            }
        }
    }
}
