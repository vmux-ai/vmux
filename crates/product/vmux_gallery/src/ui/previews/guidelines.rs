#![allow(non_snake_case)]

use crate::GalleryUiState;
use dioxus::prelude::*;

#[component]
pub(crate) fn GuidelinesPreview(state: GalleryUiState) -> Element {
    let _ = state;
    let steps = [
        (
            "01",
            "Recessed Shell",
            "--shell-surface",
            "bg-shell-surface",
            "Side Sheet & window backdrop",
        ),
        (
            "02",
            "Page Canvas",
            "--background",
            "bg-background",
            "Primary workspace surface",
        ),
        (
            "03",
            "Elevated Card",
            "--card",
            "bg-card shadow-xs",
            "Active rows, cards & controls",
        ),
        (
            "04",
            "Floating Overlay",
            "--popover",
            "bg-popover shadow-sm",
            "Menus, popovers & dialogs",
        ),
    ];

    rsx! {
        div { class: "space-y-8",
            section { class: "space-y-3",
                div {
                    h2 { class: "text-base font-semibold tracking-tight text-foreground",
                        "Elevation & Surface Polarity"
                    }
                    p { class: "mt-1 text-xs leading-relaxed text-muted-foreground",
                        "Both Light and Dark follow one depth rule: darker surfaces recede, and lighter surfaces step forward."
                    }
                }
                div { class: "rounded-xl border border-border bg-shell-surface p-4",
                    div { class: "grid gap-3 sm:grid-cols-2 lg:grid-cols-4",
                        for (step, title, token, bg_class, usage) in steps {
                            div {
                                key: "g-step-{step}",
                                class: "flex flex-col justify-between rounded-lg border border-border p-3.5 {bg_class}",
                                span { class: "font-mono text-[10px] text-muted-foreground", "{step}" }
                                div { class: "mt-5",
                                    div { class: "text-xs font-semibold text-foreground", "{title}" }
                                    div { class: "mt-0.5 font-mono text-[10px] text-muted-foreground", "{token}" }
                                    p { class: "mt-1.5 text-[11px] leading-relaxed text-muted-foreground", "{usage}" }
                                }
                            }
                        }
                    }
                }
                div { class: "grid gap-3 sm:grid-cols-2",
                    div { class: "rounded-xl border border-success-border bg-success-bg/70 p-3.5",
                        div { class: "text-xs font-semibold text-success", "Do — Lighter = forward" }
                        div { class: "mt-2.5 flex items-center gap-2 rounded-lg border border-border bg-shell-surface p-2 text-xs",
                            span { class: "rounded-md bg-card px-2.5 py-1 font-medium text-foreground shadow-xs ring-1 ring-inset ring-border-subtle", "Active item" }
                            span { class: "px-2.5 py-1 text-muted-foreground", "Inactive item" }
                        }
                    }
                    div { class: "rounded-xl border border-destructive-border bg-destructive-bg/70 p-3.5",
                        div { class: "text-xs font-semibold text-destructive", "Don't — Darker = indented" }
                        div { class: "mt-2.5 flex items-center gap-2 rounded-lg border border-border bg-card p-2 text-xs",
                            span { class: "rounded-md bg-foreground/[0.11] px-2.5 py-1 font-medium text-foreground", "Active item" }
                            span { class: "px-2.5 py-1 text-muted-foreground", "Inactive item" }
                        }
                    }
                }
            }

            section { class: "space-y-3",
                div { class: "flex items-center justify-between text-xs",
                    h2 { class: "text-base font-semibold tracking-tight text-foreground", "12-Step OKLCH Neutral Scale" }
                    span { class: "font-mono text-[10px] text-muted-foreground", "--gray-1 .. --gray-12" }
                }
                div { class: "rounded-xl border border-border bg-card p-4",
                    div { class: "grid grid-cols-6 gap-2 sm:grid-cols-12",
                        for step in 1..=12 {
                            div { key: "g-gray-{step}", class: "flex flex-col items-center gap-1",
                                div {
                                    class: "h-8 w-full rounded-md ring-1 ring-inset ring-border",
                                    style: "background:var(--gray-{step});",
                                }
                                span { class: "font-mono text-[9px] text-muted-foreground", "{step}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
