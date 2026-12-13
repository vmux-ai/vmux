use dioxus::prelude::*;
use vmux_ui::components::badge::{Badge, BadgeTone};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::i18n::localize_href;
use crate::mdx::render::InlineText;
use crate::site::{SectionAnchorButton, SiteFooter, SiteNav, TryInVmuxButton};

#[component]
fn SideSheetSpecimen(scheme: &'static str) -> Element {
    rsx! {
        div {
            class: "vmux-theme-scope rounded-2xl border border-border bg-background p-4 text-foreground",
            "data-theme": "{scheme}",
            "data-desktop-qa-specimen": "side-sheet-{scheme}",
            div { class: "mb-2 flex items-center justify-between text-[11px]",
                span { class: "font-mono uppercase tracking-wider text-muted-foreground", "{scheme} · Side Sheet" }
                Badge { tone: BadgeTone::Success, dot: true, "Lighter = Forward" }
            }
            div {
                "data-qa-role": "shell",
                class: "mx-auto flex w-full max-w-[16rem] flex-col gap-1 rounded-xl bg-shell-surface p-2 text-foreground ring-1 ring-inset ring-border-subtle",
                div { class: "border-b border-border-subtle pb-2",
                    div { class: "flex items-center justify-between px-1.5 py-1",
                        div { class: "flex items-center gap-2",
                            span { class: "size-3.5 rounded-full bg-info/80" }
                            span { class: "text-xs font-medium text-foreground", "PR Review" }
                        }
                        span { class: "rounded-full border border-border bg-card px-1.5 py-px text-[10px] font-medium text-foreground shadow-xs", "Local-only" }
                    }
                    div { class: "mt-1 px-1.5",
                        span {
                            "data-qa-role": "recessed-well",
                            class: "inline-block rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                            "vmux://git/"
                        }
                    }
                }
                div { class: "border-b border-border-subtle py-2",
                    div { class: "mb-1.5 px-1.5 text-[11px] font-semibold text-foreground", "Bookmarks" }
                    div { class: "grid grid-cols-5 gap-1 px-1",
                        div {
                            "data-qa-role": "active-pin",
                            class: "flex h-8 items-center justify-center rounded-md bg-card text-foreground shadow-xs ring-1 ring-inset ring-border-subtle",
                            LineIconView { icon: LineIcon::GitBranch, class: "size-3.5".to_string() }
                        }
                        for icon in [LineIcon::Brain, LineIcon::File, LineIcon::Globe, LineIcon::Clock] {
                            div { class: "flex h-8 items-center justify-center rounded-md text-muted-foreground",
                                LineIconView { icon, class: "size-3.5".to_string() }
                            }
                        }
                    }
                }
                div { class: "pt-2",
                    div { class: "mb-1.5 px-1.5 text-[11px] font-semibold text-foreground", "Stack 1" }
                    div {
                        "data-qa-role": "active-row",
                        class: "flex h-8 items-center gap-2 rounded-md bg-card px-2 text-xs font-medium text-foreground shadow-xs ring-1 ring-inset ring-border-subtle",
                        LineIconView { icon: LineIcon::GitBranch, class: "size-3.5 shrink-0".to_string() }
                        span { class: "truncate", "Git · pulse-api" }
                    }
                    div { class: "mt-0.5 flex h-8 items-center gap-2 rounded-md px-2 text-xs text-muted-foreground",
                        LineIconView { icon: LineIcon::File, class: "size-3.5 shrink-0".to_string() }
                        span { class: "truncate", "src/router.rs" }
                    }
                }
            }
        }
    }
}

#[component]
fn StartPageSpecimen(scheme: &'static str) -> Element {
    rsx! {
        div {
            class: "vmux-theme-scope rounded-2xl border border-border bg-background p-5 text-foreground",
            "data-theme": "{scheme}",
            "data-desktop-qa-specimen": "start-page-{scheme}",
            "data-qa-role": "canvas",
            div { class: "mb-3 flex items-center justify-between text-[11px]",
                span { class: "font-mono uppercase tracking-wider text-muted-foreground", "{scheme} · Start Page & Composer" }
                span { class: "rounded-full border border-border bg-card px-2 py-0.5 text-[10px] font-medium text-foreground shadow-xs", "Local-only" }
            }
            div { class: "mx-auto max-w-md space-y-3",
                div {
                    "data-qa-role": "forward-card",
                    class: "rounded-xl border border-border bg-card p-3 shadow-xs",
                    div { class: "text-xs text-muted-foreground", "Type / for commands or @ for files" }
                    div { class: "mt-3 flex items-center justify-between",
                        div { class: "flex items-center gap-2 text-[11px] text-muted-foreground",
                            span { class: "font-medium text-foreground", "Codex" }
                            span { "pulse-api" }
                        }
                        Button { variant: ButtonVariant::Primary, size: ButtonSize::Xs, "Send" }
                    }
                }
                div { class: "grid grid-cols-3 gap-2",
                    for label in ["Explain project", "Review diff", "Fix failing test"] {
                        div {
                            key: "{label}",
                            class: "rounded-lg border border-border bg-card px-2.5 py-2 text-center text-[11px] font-medium text-foreground shadow-xs",
                            "{label}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn HeaderChromeSpecimen(scheme: &'static str) -> Element {
    rsx! {
        div {
            class: "vmux-theme-scope rounded-2xl border border-border bg-shell-surface p-4 text-foreground",
            "data-theme": "{scheme}",
            "data-desktop-qa-specimen": "header-chrome-{scheme}",
            div { class: "flex items-center gap-2",
                div { class: "flex items-center gap-1 rounded-t-lg bg-card px-3 py-1.5 text-xs font-medium text-foreground shadow-xs ring-1 ring-inset ring-border-subtle",
                    LineIconView { icon: LineIcon::GitBranch, class: "size-3".to_string() }
                    span { "PR Review" }
                }
                div { class: "flex items-center gap-1 rounded-t-lg px-3 py-1.5 text-xs text-muted-foreground",
                    LineIconView { icon: LineIcon::Brain, class: "size-3".to_string() }
                    span { "Start" }
                }
                div { class: "ml-auto flex items-center gap-1.5",
                    span { class: "inline-flex items-center gap-1 rounded-md border border-border bg-card px-2 py-1 text-[11px] font-medium text-foreground shadow-xs",
                        LineIconView { icon: LineIcon::Pencil, class: "size-3".to_string() }
                        span { "3" }
                    }
                    span { class: "inline-flex items-center gap-1 rounded-full bg-card px-2.5 py-1 text-[11px] font-medium text-foreground shadow-xs",
                        "Gregor"
                    }
                }
            }
            div { class: "mt-1 flex items-center gap-2 rounded-lg bg-card px-3 py-1.5 text-xs text-muted-foreground shadow-xs ring-1 ring-inset ring-border-subtle",
                span { class: "font-mono text-foreground", "vmux://git/" }
                span { class: "ml-auto font-mono text-[10px]", "⌘K · ⌘⇧A" }
            }
        }
    }
}

#[component]
fn SessionGitReviewSpecimen(scheme: &'static str) -> Element {
    rsx! {
        div {
            class: "vmux-theme-scope rounded-2xl border border-border bg-background p-4 text-foreground",
            "data-theme": "{scheme}",
            "data-desktop-qa-specimen": "session-git-{scheme}",
            div { class: "mb-3 flex items-center justify-between text-[11px]",
                span { class: "font-mono uppercase tracking-wider text-muted-foreground", "{scheme} · 2-Pane Session + Git Inline Review" }
                Badge { tone: BadgeTone::Info, "PR #1965 Synced" }
            }
            div { class: "grid gap-3 md:grid-cols-2",
                div { class: "flex flex-col justify-between rounded-xl border border-border bg-card p-3 shadow-xs",
                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between text-xs",
                            span { class: "font-semibold text-foreground", "Session · Codex" }
                            Badge { tone: BadgeTone::Success, dot: true, "Active" }
                        }
                        div { class: "rounded-lg bg-background p-2.5 text-xs text-foreground",
                            "Address #1 on src/router.rs:42 — cap exponential backoff at policy.max_backoff_ms."
                        }
                        div { class: "rounded-lg border border-border-subtle bg-card p-2.5 text-xs text-muted-foreground",
                            "Updated RetryPolicy::delay and ran 14 unit tests (all passed). Marked #1 resolved."
                        }
                    }
                    div { class: "mt-3 flex items-center justify-end gap-1.5",
                        Button { variant: ButtonVariant::Secondary, size: ButtonSize::Xs, "Open PR" }
                        Button { variant: ButtonVariant::Primary, size: ButtonSize::Xs, "Submit Review" }
                    }
                }
                div { class: "rounded-xl border border-border bg-card p-3 shadow-xs",
                    div { class: "mb-2 flex items-center justify-between text-xs",
                        span { class: "font-mono font-medium text-foreground", "src/router.rs" }
                        span { class: "font-mono text-[10px] text-success", "+3 −1" }
                    }
                    div { class: "overflow-hidden rounded-lg border border-border-subtle font-mono text-[11px]",
                        div { class: "bg-git-removed px-2.5 py-1 text-git-removed-foreground", "- let delay = base << shift;" }
                        div { class: "bg-git-added px-2.5 py-1 text-git-added-foreground", "+ let delay = (base << shift).min(max);" }
                        div { class: "border-t border-primary/20 bg-primary-bg px-2.5 py-2 font-sans text-[11px]",
                            div { class: "flex items-center justify-between gap-2",
                                span { class: "font-medium text-foreground", "#1 · Cap exponential backoff" }
                                span { class: "rounded bg-card px-1.5 py-px font-mono text-[9px] text-foreground shadow-xs", "Send to Session" }
                            }
                        }
                        div { class: "border-t border-border-subtle bg-card px-2.5 py-2 font-sans text-[11px]",
                            div { class: "flex items-center justify-between gap-2",
                                span { class: "text-muted-foreground", "@alice · GitHub: Also add overflow test" }
                                span { class: "rounded border border-border px-1.5 py-px font-mono text-[9px] text-foreground", "Synced" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn UiDesktopGallery() -> Element {
    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "group/try border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "Vmux Desktop · Product Surface Gallery & Visual QA"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "Vmux Desktop Exclusive Components"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            InlineText { text: "Every shared Desktop surface—Side Sheet, Window Header, Start Page, 2-pane Session + Git Inline Review, and Annotations—rendered side by side in Light and Dark and verified automatically in Headless Chromium CI so visual regressions never require manual builds.".to_string() }
                        }
                        div { class: "mt-7 flex flex-wrap items-center gap-3",
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "{localize_href(\"/ui\")}",
                                "← SDK Primitives (/ui)"
                            }
                            TryInVmuxButton { url: "vmux://ui/".to_string() }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl divide-y divide-border px-6 pb-16",
                    section { id: "side-sheet", "data-ui-section": "desktop-side-sheet", class: "scroll-mt-24 py-12",
                        p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Desktop Chrome" }
                        h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                            span { "Side Sheet · Polarity & Depth" }
                            SectionAnchorButton { id: "side-sheet".to_string() }
                        }
                        p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                            InlineText { text: "The Side Sheet rests on recessed `--shell-surface`, recessed inset pills (`vmux://git/`) sink subtly into `--muted`, and active pins and stack rows pop forward on elevated `--card` in both Light and Dark.".to_string() }
                        }
                        div { class: "mt-5 grid gap-4 lg:grid-cols-2",
                            SideSheetSpecimen { scheme: "light" }
                            SideSheetSpecimen { scheme: "dark" }
                        }
                    }

                    section { id: "header-chrome", "data-ui-section": "desktop-header-chrome", class: "scroll-mt-24 py-12",
                        p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Desktop Chrome" }
                        h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                            span { "Window Header · Tabs, Address & Annotation Trigger" }
                            SectionAnchorButton { id: "header-chrome".to_string() }
                        }
                        div { class: "mt-5 grid gap-4 lg:grid-cols-2",
                            HeaderChromeSpecimen { scheme: "light" }
                            HeaderChromeSpecimen { scheme: "dark" }
                        }
                    }

                    section { id: "start-page", "data-ui-section": "desktop-start-page", class: "scroll-mt-24 py-12",
                        p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Workspace Surface" }
                        h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                            span { "Start Page & Prompt Composer" }
                            SectionAnchorButton { id: "start-page".to_string() }
                        }
                        div { class: "mt-5 grid gap-4 lg:grid-cols-2",
                            StartPageSpecimen { scheme: "light" }
                            StartPageSpecimen { scheme: "dark" }
                        }
                    }

                    section { id: "session-git-review", "data-ui-section": "desktop-session-git", class: "scroll-mt-24 py-12",
                        p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Review Surface" }
                        h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                            span { "2-Pane Session + Git Inline Review & GitHub Sync" }
                            SectionAnchorButton { id: "session-git-review".to_string() }
                        }
                        div { class: "mt-5 space-y-4",
                            SessionGitReviewSpecimen { scheme: "light" }
                            SessionGitReviewSpecimen { scheme: "dark" }
                        }
                    }
                }
            }
            SiteFooter {}
        }
    }
}
