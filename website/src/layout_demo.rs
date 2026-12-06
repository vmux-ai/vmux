use dioxus::prelude::*;

use crate::i18n::{t, t_or};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitPreset {
    Row,
    PrimaryColumn,
    Grid,
}

impl SplitPreset {
    const ALL: &'static [(Self, &'static str, &'static str, &'static str)] = &[
        (Self::Row, "layout-preset-row", "Split horizontal", "⌘D"),
        (
            Self::PrimaryColumn,
            "layout-preset-primary",
            "Primary + column",
            "⌘⇧D",
        ),
        (Self::Grid, "layout-preset-grid", "4-pane grid", "tmux grid"),
    ];
}

#[derive(PartialEq, Eq)]
struct DemoPane {
    id: &'static str,
    kind: &'static str,
    title: &'static str,
    route: &'static str,
    history: &'static str,
    summary: &'static str,
}

struct DemoSpace {
    name: &'static str,
    tabs: &'static [&'static str],
    panes: &'static [DemoPane],
}

const SPACES: &[DemoSpace] = &[
    DemoSpace {
        name: "Dev · vmux",
        tabs: &["01 Code + Preview", "02 PR + CI"],
        panes: &[
            DemoPane {
                id: "session",
                kind: "Session",
                title: "Claude · vmx-402",
                route: "vmux://sessions/vmx-402",
                history: "← 2 steps · worktree: vmx-402",
                summary: "ACP turn running beside editor and terminal",
            },
            DemoPane {
                id: "code",
                kind: "Code",
                title: "website/src/features.rs",
                route: "vmux://projects/vmux/features.rs",
                history: "← landing.rs · LSP: 0 errors",
                summary: "Native Rust LSP diagnostics + inline Git diff",
            },
            DemoPane {
                id: "terminal",
                kind: "Terminal",
                title: "cargo test --lib",
                route: "vmux://terminal/vmx-402",
                history: "PTY active · exit 0 (0.10s)",
                summary: "Persistent local PTY bound to worktree cwd",
            },
            DemoPane {
                id: "browser",
                kind: "Browser",
                title: "localhost:8080/features",
                route: "http://localhost:8080/features",
                history: "← /use-cases · independent pane history",
                summary: "Live Chromium preview inspecting local server",
            },
        ],
    },
    DemoSpace {
        name: "Research · Lisbon",
        tabs: &["01 Flights", "02 Hotels"],
        panes: &[
            DemoPane {
                id: "flight-session",
                kind: "Session",
                title: "Gemini · Lisbon trip",
                route: "vmux://sessions/lisbon",
                history: "← 3 steps · read-only Knowledge",
                summary: "Compares total baggage + door-to-door fares",
            },
            DemoPane {
                id: "airline",
                kind: "Browser",
                title: "Air France · CDG → LIS",
                route: "https://wwws.airfrance.fr/",
                history: "← Transavia · independent pane history",
                summary: "Live Chromium booking page with shared context",
            },
            DemoPane {
                id: "knowledge",
                kind: "Knowledge",
                title: "lisbon-weekend.md",
                route: "vmux://knowledge/lisbon-weekend",
                history: "Tier 2 · patched live via patch_knowledge",
                summary: "Structured 3-option fare comparison shortlist",
            },
            DemoPane {
                id: "bookmarks",
                kind: "Bookmarks",
                title: "Trips / Lisbon / Flights",
                route: "vmux://bookmarks/trips/lisbon",
                history: "4 saved offers · folder hierarchy",
                summary: "Saved live booking URLs ready for checkout",
            },
        ],
    },
];

#[component]
pub fn TmuxLayoutDemo() -> Element {
    let mut space_idx = use_signal(|| 0usize);
    let mut tab_idx = use_signal(|| 0usize);
    let mut preset = use_signal(|| SplitPreset::PrimaryColumn);
    let mut focused_idx = use_signal(|| 0usize);

    let space = &SPACES[space_idx().min(SPACES.len() - 1)];
    let active_tab = tab_idx().min(space.tabs.len() - 1);
    let current_preset = preset();
    let visible_count = match current_preset {
        SplitPreset::Row => 2,
        SplitPreset::PrimaryColumn => 3,
        SplitPreset::Grid => 4,
    };
    let focused = focused_idx().min(visible_count - 1);
    let active_pane = &space.panes[focused];

    rsx! {
        div { class: "bg-code-bg p-4 sm:p-5",
            div { class: "flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3",
                div { class: "flex flex-wrap items-center gap-1.5",
                    span { class: "mr-1 font-mono text-[10px] uppercase tracking-[0.14em] text-text-faint",
                        "Space"
                    }
                    for (idx, item) in SPACES.iter().enumerate() {
                        button {
                            r#type: "button",
                            aria_pressed: if idx == space_idx() { "true" } else { "false" },
                            class: if idx == space_idx() {
                                "rounded-md bg-white/[0.1] px-2.5 py-1 font-mono text-xs text-text shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]"
                            } else {
                                "rounded-md px-2.5 py-1 font-mono text-xs text-text-muted hover:bg-white/[0.04] hover:text-text"
                            },
                            onclick: move |_| {
                                space_idx.set(idx);
                                tab_idx.set(0);
                                focused_idx.set(0);
                            },
                            "{item.name}"
                        }
                    }
                }
                div { class: "flex flex-wrap items-center gap-1.5",
                    for (kind, key, label, shortcut) in SplitPreset::ALL {
                        button {
                            r#type: "button",
                            aria_pressed: if *kind == current_preset { "true" } else { "false" },
                            class: if *kind == current_preset {
                                "inline-flex items-center gap-1.5 rounded-md border border-border-strong bg-white/[0.08] px-2.5 py-1 font-mono text-[11px] text-text"
                            } else {
                                "inline-flex items-center gap-1.5 rounded-md border border-border px-2.5 py-1 font-mono text-[11px] text-text-muted hover:border-border-strong hover:text-text"
                            },
                            onclick: move |_| {
                                preset.set(*kind);
                                focused_idx.set(0);
                            },
                            "{t_or(key, label)}"
                            span { class: "text-text-faint", "{shortcut}" }
                        }
                    }
                }
            }

            div { class: "mt-3 flex flex-wrap items-center justify-between gap-2",
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[10px] uppercase tracking-[0.14em] text-text-faint",
                        "Tabs"
                    }
                    for (idx, tab) in space.tabs.iter().enumerate() {
                        button {
                            r#type: "button",
                            class: if idx == active_tab {
                                "rounded-md border border-border-strong bg-surface px-2.5 py-0.5 font-mono text-[11px] text-text"
                            } else {
                                "rounded-md border border-transparent px-2.5 py-0.5 font-mono text-[11px] text-text-muted hover:text-text"
                            },
                            onclick: move |_| tab_idx.set(idx),
                            "{tab}"
                        }
                    }
                }
                span { class: "font-mono text-[11px] text-text-faint",
                    "Focus: {active_pane.kind} · {active_pane.route}"
                }
            }

            PaneGrid {
                preset: current_preset,
                focused,
                panes: space.panes,
                on_focus: move |idx| focused_idx.set(idx),
            }
        }
    }
}

#[component]
fn PaneGrid(
    preset: SplitPreset,
    focused: usize,
    panes: &'static [DemoPane],
    on_focus: EventHandler<usize>,
) -> Element {
    match preset {
        SplitPreset::Row => rsx! {
            div { class: "mt-3 grid gap-2.5 sm:grid-cols-2",
                for idx in 0..2 {
                    PaneCard {
                        pane: &panes[idx],
                        active: idx == focused,
                        tall: true,
                        on_select: move |_| on_focus.call(idx),
                    }
                }
            }
        },
        SplitPreset::PrimaryColumn => rsx! {
            div { class: "mt-3 grid gap-2.5 sm:grid-cols-[1.15fr_1fr]",
                PaneCard {
                    pane: &panes[0],
                    active: focused == 0,
                    tall: true,
                    on_select: move |_| on_focus.call(0),
                }
                div { class: "grid gap-2.5",
                    PaneCard {
                        pane: &panes[1],
                        active: focused == 1,
                        tall: false,
                        on_select: move |_| on_focus.call(1),
                    }
                    PaneCard {
                        pane: &panes[2],
                        active: focused == 2,
                        tall: false,
                        on_select: move |_| on_focus.call(2),
                    }
                }
            }
        },
        SplitPreset::Grid => rsx! {
            div { class: "mt-3 grid gap-2.5 sm:grid-cols-2",
                for idx in 0..4 {
                    PaneCard {
                        pane: &panes[idx],
                        active: idx == focused,
                        tall: false,
                        on_select: move |_| on_focus.call(idx),
                    }
                }
            }
        },
    }
}

#[component]
fn PaneCard(
    pane: &'static DemoPane,
    active: bool,
    tall: bool,
    on_select: EventHandler<()>,
) -> Element {
    let height = if tall {
        "min-h-[11rem]"
    } else {
        "min-h-[6.5rem]"
    };
    let border = if active {
        "border-text/50 bg-surface shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]"
    } else {
        "border-border bg-surface/55 hover:border-border-strong hover:bg-surface/80"
    };
    rsx! {
        button {
            r#type: "button",
            aria_pressed: if active { "true" } else { "false" },
            class: "flex w-full cursor-pointer flex-col justify-between rounded-lg border p-3.5 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 {height} {border}",
            onclick: move |_| on_select.call(()),
            div { class: "w-full",
                div { class: "flex items-center justify-between gap-2",
                    span { class: "inline-flex items-center gap-1.5 font-mono text-[10px] uppercase tracking-[0.12em] text-text-faint",
                        span { class: if active { "h-1.5 w-1.5 rounded-full bg-text" } else { "h-1.5 w-1.5 rounded-full bg-border-strong" } }
                        "{pane.kind}"
                    }
                    if active {
                        span { class: "rounded bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px] text-text",
                            "{t(\"layout-focused-badge\")}"
                        }
                    }
                }
                p { class: "mt-2 text-sm font-medium text-text", "{pane.title}" }
                p { class: "mt-1 text-xs leading-relaxed text-text-muted", {t_or(&format!("layout-pane-{}-summary", pane.id), pane.summary)} }
            }
            div { class: "mt-3 flex items-center justify-between gap-2 border-t border-border/70 pt-2 font-mono text-[10px] text-text-faint",
                span { class: "truncate", "{pane.history}" }
                span { class: "shrink-0", "{pane.id}" }
            }
        }
    }
}
