use dioxus::prelude::*;
use vmux_api::knowledge::{MarkdownRevisionDiffState, MarkdownRevisionRowKind};
use vmux_ui::i18n::translate;

#[component]
pub(super) fn MarkdownRevisionDiffView(diff: MarkdownRevisionDiffState) -> Element {
    rsx! {
        div { class: "flex min-h-0 flex-1 flex-col bg-background text-foreground",
            header { class: "grid grid-cols-2 items-center border-b border-border/60 bg-card/60 px-3 py-1.5 text-[11px] text-muted-foreground",
                div { class: "flex items-center gap-2 truncate pr-3",
                    span { class: "font-medium text-foreground", "{diff.baseline_label}" }
                }
                div { class: "flex items-center justify-between gap-2 border-l border-border/50 pl-3",
                    span { class: "truncate font-medium text-foreground", "{diff.current_label}" }
                    div { class: "flex shrink-0 items-center gap-1.5 font-mono text-[10px] tabular-nums",
                        span { class: "text-success", "+{diff.added}" }
                        span { class: "text-destructive", "-{diff.removed}" }
                    }
                }
            }
            if !diff.has_changes {
                div { class: "flex min-h-0 flex-1 items-center justify-center p-8 text-xs text-muted-foreground",
                    {translate("editor-revision-no-changes")}
                }
            } else {
                div { class: "min-h-0 flex-1 overflow-auto font-mono text-xs leading-5",
                    for (index, row) in diff.rows.into_iter().enumerate() {
                        {
                            let (left_tone, right_tone) = match row.kind {
                                MarkdownRevisionRowKind::Context => ("", ""),
                                MarkdownRevisionRowKind::Added => ("bg-foreground/[0.02]", "bg-success/12"),
                                MarkdownRevisionRowKind::Removed => ("bg-destructive/12", "bg-foreground/[0.02]"),
                                MarkdownRevisionRowKind::Modified => ("bg-destructive/12", "bg-success/12"),
                            };
                            let left_no = row.left_line.map(|n| n.to_string()).unwrap_or_default();
                            let right_no = row.right_line.map(|n| n.to_string()).unwrap_or_default();
                            rsx! {
                                div {
                                    key: "rev-{index}",
                                    class: "grid grid-cols-2 border-b border-border/30",
                                    div { class: "flex min-w-0 items-start gap-2 px-2 py-0.5 {left_tone}",
                                        span { class: "w-8 shrink-0 select-none text-right text-[10px] tabular-nums text-muted-foreground/65", "{left_no}" }
                                        span { class: "min-w-0 flex-1 whitespace-pre-wrap break-words", "{row.left_text}" }
                                    }
                                    div { class: "flex min-w-0 items-start gap-2 border-l border-border/50 px-2 py-0.5 {right_tone}",
                                        span { class: "w-8 shrink-0 select-none text-right text-[10px] tabular-nums text-muted-foreground/65", "{right_no}" }
                                        span { class: "min-w-0 flex-1 whitespace-pre-wrap break-words", "{row.right_text}" }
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
