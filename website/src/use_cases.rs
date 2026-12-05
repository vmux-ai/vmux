use dioxus::prelude::*;

use crate::Route;
use crate::icons::DocIcon;
use crate::site::{CopyButton, DownloadButton, SiteFooter, SiteNav};

struct CaseItem {
    slug: &'static str,
    number: &'static str,
    category: &'static str,
    title: &'static str,
    lead: &'static str,
    prompt: &'static str,
    screenshot: &'static str,
    screenshot_alt: &'static str,
    caption: &'static str,
    steps: [(&'static str, &'static str); 4],
    links: &'static [(&'static str, &'static str)],
}

const USE_CASES: &[CaseItem] = &[
    CaseItem {
        slug: "make-a-pr",
        number: "01",
        category: "Engineering",
        title: "Fix a bug and open a PR",
        lead: "Keep the running app, source files, Git diff, and Terminal test output in one window from reproduction to merge.",
        prompt: "Fix the login button staying disabled after a valid email is entered. Reproduce the issue, make the change on a task branch, add a regression test, and run the project's checks. Show me the diff and the result before publishing it.",
        screenshot: "/screenshots/usecase-make-a-pr.png",
        screenshot_alt: "Vmux Desktop showing live web preview beside Rust Code Editor and Terminal running cargo test",
        caption: "Live web preview + Rust Code editor + Terminal running git diff and cargo test in one 14-inch workspace.",
        steps: [
            (
                "Reproduce live",
                "Open the app in Browser alongside its Project folder, Code editor, and Terminal.",
            ),
            (
                "Isolate on a task branch",
                "Project tools prepare a clean worktree while the agent inspects files and edits code.",
            ),
            (
                "Verify diff and checks",
                "Refresh Browser, inspect Git changes directly, and read real Terminal test output.",
            ),
            (
                "Open and follow the PR",
                "Push the branch, track CI and review comments in Browser, and iterate in the same Session.",
            ),
        ],
        links: &[
            ("Code & Git", "code-and-git"),
            ("Terminal", "terminal"),
            ("Projects & Sessions", "workspace"),
            ("DX Getting started", "getting-started"),
        ],
    },
    CaseItem {
        slug: "book-a-flight",
        number: "02",
        category: "Travel",
        title: "Compare and book a flight",
        lead: "Keep live airline pages, baggage rules, and final checkout prices open side by side before booking yourself.",
        prompt: "Find Paris–Lisbon flights for my weekend trip. Leave Friday after 18:00, return Sunday evening, and include one cabin bag. My budget is €300. Show three options with the full price and booking links.",
        screenshot: "/screenshots/usecase-flight.png",
        screenshot_alt: "Live Lisbon travel guide beside a Paris-to-Lisbon flight comparison shortlist in Vmux Desktop",
        caption: "Live Lisbon travel map alongside a Knowledge flight shortlist comparing airlines, bags, and total prices.",
        steps: [
            (
                "Share your constraints",
                "Give dates, airports, baggage, and budget—or point the Session at your travel note in Knowledge.",
            ),
            (
                "Compare real seller totals",
                "Keep shortlisted airline tabs visible so you verify schedules, connections, and fees directly.",
            ),
            (
                "Review before checkout",
                "Check passenger details and total cost on the airline page and complete payment yourself.",
            ),
            (
                "Save confirmation in Knowledge",
                "Store flight times, booking reference, and links in a trip Project note for quick return.",
            ),
        ],
        links: &[
            ("Browser", "browser"),
            ("Bookmarks", "bookmarks"),
            ("Knowledge", "knowledge"),
            ("Layout", "layout"),
        ],
    },
    CaseItem {
        slug: "shopping",
        number: "03",
        category: "Research",
        title: "Compare options before buying",
        lead: "Track specs, independent reviews, and return policies across panes and distill a clean shortlist in Knowledge.",
        prompt: "Compare 14-inch laptops with at least 24 GB RAM, quiet thermals under Rust builds, and all-day battery. Open the product pages and summarize memory, battery, weight, return policy, and price.",
        screenshot: "/screenshots/usecase-shopping.png",
        screenshot_alt: "Live Apple MacBook Pro product page beside a 14-inch laptop comparison table in Vmux Desktop",
        caption: "Live product specs alongside a structured Knowledge comparison table so you verify every detail before buying.",
        steps: [
            (
                "Define must-haves",
                "Include budget, delivery country, and dealbreakers in a dedicated shopping Session.",
            ),
            (
                "Inspect live listings",
                "Keep seller and review pages open beside the Session to verify stock and shipping costs.",
            ),
            (
                "Keep a reusable shortlist",
                "Save specs, prices, and links in a Knowledge note and group sources in a Bookmark folder.",
            ),
            (
                "Complete checkout directly",
                "Review final cart totals, delivery dates, and return terms yourself in Browser.",
            ),
        ],
        links: &[
            ("Browser", "browser"),
            ("Knowledge", "knowledge"),
            ("Bookmarks", "bookmarks"),
            ("Agents", "agents"),
        ],
    },
    CaseItem {
        slug: "cooking",
        number: "04",
        category: "Personal",
        title: "Plan and cook dinner",
        lead: "Turn ingredients on hand into a clear recipe, a short missing-items list, and a repeatable note for next time.",
        prompt: "Find a vegetarian dinner for two using chickpeas, spinach, and rice, ready in about 25 minutes. Show a recipe source, what else I need, and a practical step order.",
        screenshot: "/screenshots/usecase-cooking.png",
        screenshot_alt: "Live Chana masala recipe page beside a 25-minute Chickpea and Spinach Rice note in Vmux Desktop",
        caption: "Keep the live recipe reference beside your adapted ingredients, missing items, and timed cooking steps.",
        steps: [
            (
                "Start with what you have",
                "List ingredients, time limit, and equipment—or reuse dietary preferences saved in Knowledge.",
            ),
            (
                "Choose a recipe you can follow",
                "Keep the source page open beside the Session to scale portions or swap missing ingredients.",
            ),
            (
                "Fill only the gaps",
                "Generate a compact shopping list for missing items and reuse it across weekly meal Sessions.",
            ),
            (
                "Save what worked",
                "Store your adapted recipe, timing tweaks, and substitutions in Knowledge for next time.",
            ),
        ],
        links: &[
            ("Knowledge", "knowledge"),
            ("Agents", "agents"),
            ("Browser", "browser"),
            ("Start with Vmux", "getting-things-done"),
        ],
    },
];

#[component]
pub fn UseCases() -> Element {
    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                Hero {}
                CaseList {}
                ClosingCta {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn Hero() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 pb-14 pt-14 sm:pb-16 sm:pt-20",
                p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                    "Use cases · Real workspaces · Browser + Agent + Harness"
                }
                h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "Real tasks, end to end."
                }
                p { class: "mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    "See how people pair live Chromium pages, any ACP agent, and native workspace tools—from shipping a pull request to planning trips, researching purchases, and cooking dinner."
                }
                div { class: "mt-8 flex flex-wrap items-center gap-2",
                    for case in USE_CASES {
                        a {
                            class: "action-spring rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted no-underline hover:border-border-strong hover:bg-surface hover:text-text sm:text-sm",
                            href: "#{case.slug}",
                            "{case.number} · {case.title}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CaseList() -> Element {
    rsx! {
        div { class: "divide-y divide-border",
            for case in USE_CASES {
                CaseSection {
                    slug: case.slug.to_string(),
                    number: case.number.to_string(),
                    category: case.category.to_string(),
                    title: case.title.to_string(),
                    lead: case.lead.to_string(),
                    prompt: case.prompt.to_string(),
                    screenshot: case.screenshot.to_string(),
                    screenshot_alt: case.screenshot_alt.to_string(),
                    caption: case.caption.to_string(),
                    steps: case
                        .steps
                        .iter()
                        .map(|(head, detail)| ((*head).to_string(), (*detail).to_string()))
                        .collect(),
                    links: case
                        .links
                        .iter()
                        .map(|(label, target)| ((*label).to_string(), (*target).to_string()))
                        .collect(),
                }
            }
        }
    }
}

#[component]
fn CaseSection(
    slug: String,
    number: String,
    category: String,
    title: String,
    lead: String,
    prompt: String,
    screenshot: String,
    screenshot_alt: String,
    caption: String,
    steps: Vec<(String, String)>,
    links: Vec<(String, String)>,
) -> Element {
    rsx! {
        section { id: "{slug}", class: "scroll-mt-24",
            div { class: "mx-auto max-w-6xl px-6 py-16 sm:py-24",
                div { class: "grid gap-10 lg:grid-cols-[0.95fr_1.05fr] lg:items-start lg:gap-14",
                    div {
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{number} — {category}"
                        }
                        h2 { class: "mt-3 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-4xl",
                            "{title}"
                        }
                        p { class: "mt-4 text-base leading-relaxed text-text-muted",
                            "{lead}"
                        }
                        div { class: "mt-6 overflow-hidden rounded-xl border border-border bg-code-bg",
                            div { class: "flex items-center justify-between border-b border-border px-4 py-2 font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                                span { "Example prompt" }
                                CopyButton {
                                    text: prompt.clone(),
                                    toast_message: "Prompt copied".to_string(),
                                }
                            }
                            p { class: "p-4 font-mono text-xs leading-relaxed text-text sm:text-sm",
                                "“{prompt}”"
                            }
                        }
                        ol { class: "mt-6 divide-y divide-border border-y border-border",
                            for (idx, (head, detail)) in steps.into_iter().enumerate() {
                                li { class: "flex items-baseline gap-4 py-3.5",
                                    span { class: "shrink-0 font-mono text-xs text-text-faint",
                                        "0{idx + 1}"
                                    }
                                    div {
                                        p { class: "text-sm font-medium text-text", "{head}" }
                                        p { class: "mt-0.5 text-xs leading-relaxed text-text-muted", "{detail}" }
                                    }
                                }
                            }
                        }
                        div { class: "mt-6 flex flex-wrap gap-x-5 gap-y-2 text-sm",
                            for (label, target) in links {
                                Link {
                                    class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                                    to: Route::DocPage { slug: target.clone() },
                                    DocIcon { slug: target }
                                    "{label}"
                                    span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                                }
                            }
                        }
                    }
                    figure { class: "overflow-hidden rounded-xl border border-border bg-surface",
                        div { class: "flex items-center justify-between border-b border-border px-4 py-2.5 font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                            span { class: "text-text", "{number} — {category}" }
                            span { "14-inch desktop capture" }
                        }
                        img {
                            src: "{screenshot}",
                            alt: "{screenshot_alt}",
                            loading: "lazy",
                            class: "block h-auto w-full border-b border-border bg-bg",
                        }
                        figcaption { class: "px-4 py-3 text-xs leading-relaxed text-text-muted",
                            "{caption}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ClosingCta() -> Element {
    rsx! {
        section { class: "border-t border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-6 px-6 py-16 sm:flex-row sm:items-center sm:justify-between sm:py-20",
                div { class: "max-w-xl",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "Try Vmux"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "Start in the browser. Bring in your agent when you need it."
                    }
                }
                div { class: "flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                        to: Route::DocsIndex {},
                        "Read docs"
                    }
                }
            }
        }
    }
}
