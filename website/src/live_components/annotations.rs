use dioxus::prelude::*;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};

#[component]
pub(super) fn AnnotationsPreview(active_step: usize) -> Element {
    let mut tab = use_signal(|| if active_step == 1 { "diff" } else { "visual" });
    let mut resolved_one = use_signal(|| false);
    let mut dispatched = use_signal(|| false);
    let mut sent_count = use_signal(|| 0usize);

    use_effect(use_reactive!(|(active_step)| {
        if active_step == 1 {
            tab.set("diff");
        } else {
            tab.set("visual");
        }
    }));

    let open_count = if dispatched() {
        0
    } else if resolved_one() {
        2
    } else {
        3
    };

    rsx! {
        div {
            "data-vmux-annotations-preview": "true",
            class: "overflow-hidden rounded-2xl border border-border bg-surface/70 text-left",
            div { class: "flex items-center justify-between gap-2 border-b border-border bg-surface-elevated/80 px-4 py-2.5 text-xs",
                div { class: "flex items-center gap-2",
                    span { class: "inline-block size-2 rounded-full bg-emerald-500" }
                    span { class: "font-medium text-text", "PR Review" }
                    span { class: "font-mono text-[11px] text-text-faint", "⌘⇧A" }
                }
                div { class: "flex items-center gap-1.5",
                    Button {
                        variant: if tab() == "visual" { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        size: ButtonSize::Xs,
                        onclick: move |_| tab.set("visual"),
                        "Page Pin / Box"
                    }
                    Button {
                        variant: if tab() == "diff" { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        size: ButtonSize::Xs,
                        onclick: move |_| tab.set("diff"),
                        "Git Diff +"
                    }
                    Badge { "{open_count}" }
                }
            }
            div { class: "grid grid-cols-1 divide-y divide-border md:grid-cols-12 md:divide-x md:divide-y-0",
                div { class: "p-4 md:col-span-7",
                    if tab() == "visual" {
                        div { class: "relative rounded-xl border border-border/80 bg-bg p-4",
                            div { class: "mb-3 flex items-center justify-between text-[11px] text-text-faint",
                                span { class: "font-mono", "http://127.0.0.1:4173/dashboard" }
                                span { class: "rounded bg-surface px-1.5 py-0.5 font-mono text-[10px]", "PNG crop" }
                            }
                            div { class: "space-y-3 rounded-lg border border-dashed border-primary/60 bg-primary/5 p-3",
                                div { class: "flex items-center justify-between",
                                    span { class: "inline-flex items-center gap-1.5 text-xs font-medium text-text",
                                        span { class: "inline-flex size-4 items-center justify-center rounded-full bg-primary font-mono text-[10px] font-semibold text-primary-foreground", "1" }
                                        "Deploy now"
                                    }
                                    span { class: "rounded bg-surface px-1.5 py-0.5 font-mono text-[10px] text-text-faint", "button · [data-vmux-ref='7']" }
                                }
                                p { class: "text-[11px] text-text-muted", "Increase CTA contrast on Light theme" }
                            }
                            div { class: "mt-3 flex items-center gap-2 rounded-lg border border-border/70 bg-surface/60 px-3 py-2 text-[11px]",
                                span { class: "inline-flex size-4 shrink-0 items-center justify-center rounded-full bg-text font-mono text-[10px] font-semibold text-bg", "2" }
                                span { class: "font-mono text-text-faint", "design/frosted-card.png" }
                                span { class: "text-text-muted", "Match frosted radius" }
                            }
                        }
                    } else {
                        div { class: "overflow-hidden rounded-xl border border-border/80 bg-bg font-mono text-[11px]",
                            div { class: "border-b border-border/70 bg-surface/70 px-3 py-1.5 text-text-faint",
                                "src/router.rs · @@ -38,6 +38,9 @@"
                            }
                            div { class: "divide-y divide-border/40",
                                div { class: "flex items-center gap-2 px-3 py-1.5 text-text-faint",
                                    span { class: "w-6 text-right", "41" }
                                    span { "let shift = attempt.min(6);" }
                                }
                                div { class: "flex items-center gap-2 bg-emerald-500/10 px-3 py-1.5 text-text",
                                    span { class: "inline-flex size-4 items-center justify-center rounded bg-primary/20 text-[10px] font-semibold text-primary", "+" }
                                    span { class: "w-6 text-right text-emerald-500", "42" }
                                    span { "let delay = policy.base_backoff_ms << shift;" }
                                }
                                div { class: "bg-primary/5 px-3 py-2 font-sans text-[11px] text-text-muted",
                                    span { class: "mr-1.5 inline-flex size-4 items-center justify-center rounded-full bg-primary font-mono text-[10px] font-semibold text-primary-foreground", "3" }
                                    "Cap exponential backoff at policy.max_backoff_ms"
                                }
                            }
                        }
                    }
                }
                div { class: "flex flex-col justify-between gap-3 p-4 md:col-span-5",
                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between text-xs",
                            span { class: "font-semibold text-text", "Annotations" }
                            span { class: "font-mono text-[10px] text-text-faint", "Space · PR Review" }
                        }
                        div { class: "space-y-1.5 text-xs",
                            div { class: "flex items-start justify-between gap-2 rounded-lg border border-border/70 bg-bg/70 p-2",
                                div { class: "min-w-0",
                                    div { class: "truncate font-mono text-[10px] text-text-faint", "#1 · [data-vmux-ref='7'] · PNG" }
                                    p { class: if resolved_one() { "mt-0.5 line-through text-text-faint" } else { "mt-0.5 text-text" },
                                        "Increase CTA contrast on Light theme"
                                    }
                                }
                                Button {
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Xs,
                                    onclick: move |_| resolved_one.set(!resolved_one()),
                                    if resolved_one() { "Reopen" } else { "Done" }
                                }
                            }
                            div { class: "rounded-lg border border-border/70 bg-bg/70 p-2",
                                div { class: "truncate font-mono text-[10px] text-text-faint", "#2 · design/frosted-card.png · PNG" }
                                p { class: "mt-0.5 text-text", "Match frosted radius" }
                            }
                            div { class: "rounded-lg border border-border/70 bg-bg/70 p-2",
                                div { class: "truncate font-mono text-[10px] text-text-faint", "#3 · src/router.rs:42 (R)" }
                                p { class: "mt-0.5 text-text", "Cap exponential backoff at max_backoff_ms" }
                            }
                        }
                    }
                    div { class: "flex items-center justify-between gap-2 border-t border-border/60 pt-2.5",
                        if dispatched() {
                            span { class: "font-mono text-[11px] text-emerald-500", "Sent {sent_count()} annotations + PNG crops to Session" }
                            Button {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Xs,
                                onclick: move |_| dispatched.set(false),
                                "Reset"
                            }
                        } else {
                            span { class: "font-mono text-[10px] text-text-faint", "MCP: annotation_list" }
                            Button {
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Xs,
                                disabled: open_count == 0,
                                onclick: move |_| {
                                    sent_count.set(open_count);
                                    dispatched.set(true);
                                },
                                "Send {open_count} to Session"
                            }
                        }
                    }
                }
            }
        }
    }
}
