use dioxus::prelude::*;

use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ApprovalDecision {
    Pending,
    AllowedOnce,
    AllowedAlways,
    Denied,
}

#[component]
pub fn ToolApprovalDemo() -> Element {
    let mut decision = use_signal(|| ApprovalDecision::Pending);
    let mut show_diff = use_signal(|| true);

    rsx! {
        div { class: "flex flex-1 flex-col justify-between gap-3",
            div { class: "flex items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-2 text-xs",
                div { class: "flex items-center gap-2",
                    span { class: "inline-flex h-5 w-5 items-center justify-center rounded-md bg-text font-mono text-[10px] font-semibold text-bg",
                        "C"
                    }
                    span { class: "font-medium text-text", "Claude Code" }
                    span { class: "rounded-full border border-border bg-bg px-2 py-0.5 font-mono text-[10px] text-text-muted",
                        "worktree: vmx-724"
                    }
                }
                span {
                    class: match decision() {
                        ApprovalDecision::Pending => "rounded-full bg-amber-500/15 px-2 py-0.5 font-mono text-[10px] font-medium text-amber-600 dark:text-amber-400",
                        ApprovalDecision::AllowedOnce | ApprovalDecision::AllowedAlways => "rounded-full bg-emerald-500/15 px-2 py-0.5 font-mono text-[10px] font-medium text-emerald-600 dark:text-emerald-400",
                        ApprovalDecision::Denied => "rounded-full bg-rose-500/15 px-2 py-0.5 font-mono text-[10px] font-medium text-rose-600 dark:text-rose-400",
                    },
                    match decision() {
                        ApprovalDecision::Pending => "Awaiting approval",
                        ApprovalDecision::AllowedOnce => "Allowed once",
                        ApprovalDecision::AllowedAlways => "Allowed always",
                        ApprovalDecision::Denied => "Denied",
                    }
                }
            }

            div { class: "flex flex-1 flex-col gap-3 rounded-xl border border-border-strong bg-surface/40 p-4",
                div { class: "flex items-start justify-between gap-2",
                    div {
                        p { class: "font-mono text-[10px] uppercase tracking-[0.1em] text-text-faint",
                            "shell_exec · mutation gate"
                        }
                        p { class: "mt-1 font-mono text-xs font-medium text-text",
                            "cargo test -p vmux_layout --lib && git status --short"
                        }
                    }
                    button {
                        r#type: "button",
                        class: "shrink-0 cursor-pointer rounded-md border border-border bg-bg px-2 py-1 font-mono text-[10px] text-text-muted hover:text-text",
                        onclick: move |_| show_diff.set(!show_diff()),
                        if show_diff() { "Hide diff" } else { "Show diff" }
                    }
                }

                if show_diff() {
                    div { class: "overflow-x-auto rounded-lg border border-border bg-code-bg p-3 font-mono text-[11px] leading-relaxed",
                        div { class: "text-text-faint", "crates/product/feature/vmux_layout/src/ui/header.rs" }
                        div { class: "text-rose-600 dark:text-rose-400", "- let mask_active = false;" }
                        div { class: "text-emerald-600 dark:text-emerald-400", "+ let mask_active = privacy_masked;" }
                    }
                }

                match decision() {
                    ApprovalDecision::Pending => rsx! {
                        div { class: "mt-auto flex flex-wrap items-center gap-2 pt-1",
                            button {
                                r#type: "button",
                                class: "cursor-pointer rounded-lg bg-text px-3.5 py-1.5 text-xs font-medium text-bg hover:opacity-90",
                                onclick: move |_| decision.set(ApprovalDecision::AllowedOnce),
                                "{t(\"demo-approval-allow\")}"
                            }
                            button {
                                r#type: "button",
                                class: "cursor-pointer rounded-lg border border-border-strong bg-bg px-3.5 py-1.5 text-xs font-medium text-text hover:bg-surface",
                                onclick: move |_| decision.set(ApprovalDecision::AllowedAlways),
                                "{t(\"demo-approval-allow-always\")}"
                            }
                            button {
                                r#type: "button",
                                class: "cursor-pointer rounded-lg border border-border bg-bg px-3.5 py-1.5 text-xs font-medium text-rose-600 hover:bg-rose-500/10 dark:text-rose-400",
                                onclick: move |_| decision.set(ApprovalDecision::Denied),
                                "{t(\"demo-approval-deny\")}"
                            }
                        }
                    },
                    ApprovalDecision::AllowedOnce | ApprovalDecision::AllowedAlways => rsx! {
                        div { class: "mt-auto flex items-center justify-between gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-300",
                            span { class: "font-mono", "✓ {t(\"demo-approval-approved\")} · 18 passed; 0 failed (0.14s)" }
                            button {
                                r#type: "button",
                                class: "shrink-0 cursor-pointer font-medium underline",
                                onclick: move |_| decision.set(ApprovalDecision::Pending),
                                "{t(\"demo-interactive-reset\")}"
                            }
                        }
                    },
                    ApprovalDecision::Denied => rsx! {
                        div { class: "mt-auto flex items-center justify-between gap-2 rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-700 dark:text-rose-300",
                            span { class: "font-mono", "✕ {t(\"demo-approval-denied\")}" }
                            button {
                                r#type: "button",
                                class: "shrink-0 cursor-pointer font-medium underline",
                                onclick: move |_| decision.set(ApprovalDecision::Pending),
                                "{t(\"demo-interactive-reset\")}"
                            }
                        }
                    },
                }
            }
        }
    }
}
