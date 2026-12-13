#![allow(non_snake_case)]

use crate::GalleryUiState;
use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeTone};

#[component]
pub(crate) fn GuidelinesPreview(state: GalleryUiState) -> Element {
    let _ = state;
    rsx! {
        div { class: "space-y-6",
            div { class: "grid gap-4 lg:grid-cols-2",
                div { class: "rounded-xl border border-border bg-card p-4",
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "text-sm font-semibold text-foreground", "1. Elevation & Light Polarity" }
                        Badge { tone: BadgeTone::Success, dot: true, "Lighter = Forward" }
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-muted-foreground",
                        "Lighter surfaces step forward in both Light and Dark; darker tones indent into recessed shell surfaces and tracks."
                    }
                    div { class: "mt-3 grid gap-2 sm:grid-cols-2",
                        for (scheme, label) in [("light", "Light"), ("dark", "Dark")] {
                            div {
                                key: "g-elev-{scheme}",
                                class: "vmux-theme-scope rounded-lg border border-border bg-shell-surface p-2.5 text-foreground",
                                "data-theme": "{scheme}",
                                div { class: "font-mono text-[10px] text-muted-foreground", "{label} · Shell" }
                                div { class: "mt-1.5 rounded-md border border-border-subtle bg-background p-2",
                                    div { class: "flex gap-1.5",
                                        div { class: "flex-1 rounded bg-muted px-1.5 py-1 font-mono text-[9px] text-muted-foreground", "Indented" }
                                        div { class: "flex-1 rounded border border-border-subtle bg-card px-1.5 py-1 font-mono text-[9px] font-medium text-foreground shadow-xs", "Forward" }
                                    }
                                    div { class: "mt-1.5 rounded border border-border bg-popover px-1.5 py-1 font-mono text-[9px] font-medium text-foreground shadow-sm", "Popover" }
                                }
                            }
                        }
                    }
                    div { class: "mt-3 grid grid-cols-2 gap-2 text-[11px]",
                        div { class: "rounded-lg border border-success-border bg-success-bg p-2",
                            div { class: "font-semibold text-success", "Do" }
                            p { class: "mt-0.5 text-muted-foreground", "Elevate active rows and pins onto bg-card on recessed Side Sheet shells." }
                        }
                        div { class: "rounded-lg border border-destructive-border bg-destructive-bg p-2",
                            div { class: "font-semibold text-destructive", "Don't" }
                            p { class: "mt-0.5 text-muted-foreground", "Darken active cards in Light mode—darker reads as sunken." }
                        }
                    }
                }

                div { class: "rounded-xl border border-border bg-card p-4",
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "text-sm font-semibold text-foreground", "2. Workspace Anatomy & Motion" }
                        span { class: "font-mono text-[10px] text-muted-foreground", "Sheet · Session · Git" }
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-muted-foreground",
                        "Two primary panes keep Session and Git side by side; full files open as Stacks on top of Git on demand."
                    }
                    div { class: "mt-3 rounded-lg border border-border bg-shell-surface p-2.5",
                        div { class: "grid grid-cols-[4rem_minmax(0,1fr)_minmax(0,1fr)] gap-2",
                            div { class: "space-y-1 rounded bg-background/75 p-1.5 font-mono text-[8px]",
                                div { class: "rounded bg-card px-1 py-0.5 font-medium text-foreground shadow-xs", "Git" }
                                div { class: "px-1 py-0.5 text-muted-foreground", "router.rs" }
                            }
                            div { class: "rounded border border-border-subtle bg-background p-2 font-mono text-[9px]",
                                div { class: "font-semibold text-foreground", "Session" }
                                div { class: "mt-1 rounded bg-card p-1 text-[8px] text-muted-foreground shadow-xs", "Fixed #1 + tests" }
                            }
                            div { class: "rounded border border-border-subtle bg-background p-2 font-mono text-[9px]",
                                div { class: "font-semibold text-foreground", "Git Diff" }
                                div { class: "mt-1 rounded bg-git-added px-1 py-0.5 text-[8px] text-git-added-foreground", "+ delay.min(max)" }
                            }
                        }
                    }
                    div { class: "mt-3 grid grid-cols-2 gap-2",
                        div { class: "rounded-lg border border-border-subtle bg-background p-2",
                            div { class: "font-mono text-[9px] font-medium text-foreground", "Ease-Out Curve" }
                            svg {
                                view_box: "0 0 120 40",
                                class: "mt-1 h-8 w-full text-foreground",
                                fill: "none",
                                path { d: "M6 34 C 30 34, 42 6, 114 6", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round" }
                            }
                        }
                        div { class: "rounded-lg border border-border-subtle bg-background p-2",
                            div { class: "font-mono text-[9px] font-medium text-foreground", "Focus & 32px Rhythm" }
                            div { class: "mt-1.5 inline-flex h-7 items-center rounded border border-control-border bg-control-bg px-2 font-mono text-[9px] text-foreground ring-2 ring-ring ring-offset-1 ring-offset-background",
                                ":focus-visible"
                            }
                        }
                    }
                }
            }

            div { class: "rounded-xl border border-border bg-card p-4",
                div { class: "mb-2 flex items-center justify-between text-xs",
                    span { class: "font-semibold text-foreground", "3. 12-Step OKLCH Neutral Scale" }
                    span { class: "font-mono text-[10px] text-muted-foreground", "--gray-1 .. --gray-12" }
                }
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
