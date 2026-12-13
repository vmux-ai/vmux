#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::annotation::{
    AnnotationAnchor, AnnotationCreateRequest, AnnotationDeleteRequest, AnnotationDiffSide,
    AnnotationDispatchSessionRequest, AnnotationDraft, AnnotationDraftBodyRequest,
    AnnotationDraftCancelRequest, AnnotationDraftCommitRequest, AnnotationItem, AnnotationStatus,
    AnnotationStatusRequest,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::review::GitReviewRemoteComment;

#[component]
pub(super) fn DiffInlineDraftComposer(draft: AnnotationDraft) -> Element {
    let can_save = !draft.body.trim().is_empty();
    rsx! {
        div {
            class: "border-y border-primary/30 bg-card px-4 py-2.5 font-sans text-xs shadow-sm",
            onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
            textarea {
                autofocus: true,
                rows: 3,
                value: "{draft.body}",
                placeholder: translate("annotate-popover-placeholder"),
                class: "w-full resize-none rounded-md border border-border bg-background px-2.5 py-2 text-xs text-foreground outline-none placeholder:text-muted-foreground/70 focus:border-primary/50",
                oninput: move |event: FormEvent| {
                    let _ = send(&AnnotationDraftBodyRequest {
                        body: event.value(),
                    });
                },
                onkeydown: move |event: KeyboardEvent| {
                    event.stop_propagation();
                    if event.key() == Key::Enter
                        && (event.modifiers().meta() || event.modifiers().ctrl())
                        && can_save
                    {
                        event.prevent_default();
                        let _ = send(&AnnotationDraftCommitRequest);
                    } else if event.key() == Key::Escape {
                        event.prevent_default();
                        let _ = send(&AnnotationDraftCancelRequest);
                    }
                },
            }
            div { class: "mt-2 flex items-center justify-end gap-1.5",
                button {
                    r#type: "button",
                    class: "inline-flex h-6 cursor-pointer items-center rounded-md px-2 text-[11px] text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                    onclick: move |_| {
                        let _ = send(&AnnotationDraftCancelRequest);
                    },
                    "{translate(\"common-cancel\")}"
                }
                button {
                    r#type: "button",
                    disabled: !can_save,
                    class: "vmux-primary-action inline-flex h-6 cursor-pointer items-center rounded-md px-2.5 text-[11px] font-medium disabled:cursor-default disabled:opacity-45",
                    onclick: move |_| {
                        let _ = send(&AnnotationDraftCommitRequest);
                    },
                    "{translate(\"git-review-add-comment\")}"
                }
            }
        }
    }
}

#[component]
pub(super) fn DiffRowRemoteComments(
    comments: Vec<GitReviewRemoteComment>,
    repo_root: String,
) -> Element {
    rsx! {
        div { class: "flex flex-col gap-1.5 border-y border-border/70 bg-card/85 px-4 py-2 font-sans text-[11px]",
            for comment in comments {
                {
                    let side = if comment.side.eq_ignore_ascii_case("LEFT") {
                        AnnotationDiffSide::Left
                    } else {
                        AnnotationDiffSide::Right
                    };
                    let repo = repo_root.clone();
                    let path = comment.path.clone();
                    let line = comment.line;
                    let author = comment.author.clone();
                    let body = comment.body.clone();
                    rsx! {
                        div { key: "gh-{comment.id}", class: "flex items-start justify-between gap-2",
                            div { class: "min-w-0 flex-1",
                                div { class: "flex items-center gap-1.5 text-[10px] text-muted-foreground",
                                    span { class: "font-semibold text-foreground/85", "@{comment.author}" }
                                    span { class: "rounded bg-foreground/[0.07] px-1 py-px font-mono text-[9px]", "GitHub" }
                                }
                                p { class: "mt-0.5 whitespace-pre-wrap text-foreground/90", "{comment.body}" }
                            }
                            button {
                                r#type: "button",
                                title: translate("git-review-send-agent"),
                                class: "inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-md border border-border/70 bg-background px-2 text-[10px] font-medium text-foreground transition-colors hover:bg-foreground/[0.06]",
                                onclick: move |_| {
                                    let _ = send(&AnnotationCreateRequest {
                                        anchor: AnnotationAnchor::DiffLine {
                                            repo_root: repo.clone(),
                                            file_path: path.clone(),
                                            side,
                                            start_line: line,
                                            end_line: line,
                                            hunk_header: String::new(),
                                            code_excerpt: String::new(),
                                        },
                                        body: format!("Address GitHub PR comment from @{author}: {body}"),
                                    });
                                },
                                LineIconView { icon: LineIcon::Play, class: "size-2.5" }
                                "{translate(\"git-review-send-agent\")}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn DiffRowAnnotations(notes: Vec<AnnotationItem>) -> Element {
    rsx! {
        div { class: "flex flex-col gap-1.5 border-y border-primary/20 bg-primary/[0.06] px-4 py-2 font-sans text-[11px]",
            for note in notes {
                {
                    let send_id = note.id.clone();
                    let resolve_id = note.id.clone();
                    let delete_id = note.id.clone();
                    let stale = note.status == AnnotationStatus::Stale;
                    let dispatched = note.status == AnnotationStatus::Dispatched;
                    rsx! {
                        div { key: "{note.id}", class: "flex items-start justify-between gap-2",
                            div { class: "flex min-w-0 flex-1 items-start gap-2",
                                span { class: "inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full bg-primary/20 px-1 font-mono text-[10px] font-semibold text-primary",
                                    "#{note.number}"
                                }
                                div { class: "min-w-0 flex-1",
                                    span { class: "whitespace-pre-wrap text-foreground/90", "{note.body}" }
                                    if stale || dispatched {
                                        span {
                                            class: if stale {
                                                "ml-1.5 rounded bg-warning/15 px-1 py-px font-mono text-[9px] text-warning"
                                            } else {
                                                "ml-1.5 rounded bg-foreground/[0.08] px-1 py-px font-mono text-[9px] text-muted-foreground"
                                            },
                                            if stale {
                                                "{translate(\"annotate-status-stale\")}"
                                            } else {
                                                "{translate(\"annotate-status-dispatched\")}"
                                            }
                                        }
                                    }
                                }
                            }
                            div { class: "flex shrink-0 items-center gap-1",
                                button {
                                    r#type: "button",
                                    title: translate("git-review-send-agent"),
                                    class: "inline-flex h-5 cursor-pointer items-center gap-1 rounded bg-primary/15 px-1.5 text-[10px] font-medium text-primary transition-colors hover:bg-primary/25",
                                    onclick: move |_| {
                                        let _ = send(&AnnotationDispatchSessionRequest {
                                            ids: vec![send_id.clone()],
                                            extra_instruction: None,
                                        });
                                    },
                                    LineIconView { icon: LineIcon::Play, class: "size-2.5" }
                                    "{translate(\"git-review-send-agent\")}"
                                }
                                button {
                                    r#type: "button",
                                    title: translate("annotate-resolve"),
                                    class: "flex h-5 w-5 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-foreground/[0.08] hover:text-foreground",
                                    onclick: move |_| {
                                        let _ = send(&AnnotationStatusRequest {
                                            id: resolve_id.clone(),
                                            status: AnnotationStatus::Resolved,
                                        });
                                    },
                                    LineIconView { icon: LineIcon::Check, class: "size-3" }
                                }
                                button {
                                    r#type: "button",
                                    title: translate("common-delete"),
                                    class: "flex h-5 w-5 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-destructive/10 hover:text-destructive",
                                    onclick: move |_| {
                                        let _ = send(&AnnotationDeleteRequest {
                                            id: delete_id.clone(),
                                        });
                                    },
                                    LineIconView { icon: LineIcon::Trash, class: "size-3" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
