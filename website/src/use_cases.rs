use dioxus::prelude::*;
use dioxus_primitives::toast::{ToastOptions, use_toast};

use crate::Route;
use crate::hooks::{open_vmux_deep_link, seek_video, use_section_spy, use_video_chapters};
use crate::i18n::t;
use crate::icons::DocIcon;
use crate::site::{
    CopyButton, DownloadButton, SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE, SiteFooter, SiteNav,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseGroup {
    Everyday,
    Developers,
}

impl CaseGroup {
    const ALL: &'static [Self] = &[Self::Everyday, Self::Developers];

    const fn label(self) -> &'static str {
        match self {
            Self::Everyday => "uc-group-everyday",
            Self::Developers => "uc-group-developers",
        }
    }
}

struct CaseItem {
    slug: &'static str,
    icon_slug: &'static str,
    group: CaseGroup,
    title: &'static str,
    lead: &'static str,
    prompt: &'static str,
    screenshot: &'static str,
    screenshot_alt: &'static str,
    steps: [(&'static str, &'static str); 4],
    links: &'static [(&'static str, &'static str, &'static str)],
}

const USE_CASES: &[CaseItem] = &[
    CaseItem {
        slug: "shopping",
        icon_slug: "shopping",
        group: CaseGroup::Everyday,
        title: "Compare purchases before buying",
        lead: "Keep live product pages beside a Knowledge shortlist so you verify prices, shipping, and specs without tab chaos.",
        prompt: "Compare three 14-inch laptops under 2000 EUR for coding and travel. Include weight, battery life, RAM, and links, and save the shortlist in Knowledge.",
        screenshot: "/screenshots/usecase-shopping.png",
        screenshot_alt: "Live Apple MacBook Pro product page beside a 14-inch laptop comparison table in Vmux Desktop",
        steps: [
            (
                "Start with constraints",
                "Give budget, delivery country, and must-haves in a fresh Session.",
            ),
            (
                "Open live product pages",
                "The agent opens seller and review pages in Chromium beside the conversation.",
            ),
            (
                "Save shortlist in Knowledge",
                "Store specs, prices, and links in a note and load only the sections you need later.",
            ),
            (
                "Check out yourself",
                "Verify final cart totals, shipping dates, and return terms directly in Browser.",
            ),
        ],
        links: &[
            ("Browser", "browser", "/features#browser"),
            ("Knowledge", "knowledge", "/features#knowledge"),
            ("Bookmarks", "bookmarks", "/features#bookmarks"),
        ],
    },
    CaseItem {
        slug: "book-a-flight",
        icon_slug: "book-a-flight",
        group: CaseGroup::Everyday,
        title: "Find and book a flight",
        lead: "Compare routes, baggage rules, and total door-to-door prices beside live airline pages before checking out yourself.",
        prompt: "Find a weekend round-trip flight from Paris to Lisbon next month, nonstop preferred, under 260 EUR with carry-on included. Compare the top 3 options and total prices.",
        screenshot: "/screenshots/usecase-flight.png",
        screenshot_alt: "Live Lisbon travel guide beside a Paris-to-Lisbon flight comparison shortlist in Vmux Desktop",
        steps: [
            (
                "Set dates and budget",
                "State airports, flexibility, baggage rules, and price cap in a Session.",
            ),
            (
                "Inspect live airline pages",
                "Keep real booking pages visible so nothing hides behind teaser fares.",
            ),
            (
                "Keep trip notes in Knowledge",
                "Save candidate flights, hotels, and confirmation details for later.",
            ),
            (
                "Book directly yourself",
                "Review final fare rules and complete payment in your own Chromium pane.",
            ),
        ],
        links: &[
            ("Browser", "browser", "/features#browser"),
            ("Knowledge", "knowledge", "/features#knowledge"),
            ("Bookmarks", "bookmarks", "/features#bookmarks"),
        ],
    },
    CaseItem {
        slug: "cooking",
        icon_slug: "cooking",
        group: CaseGroup::Everyday,
        title: "Plan and cook dinner",
        lead: "Turn ingredients on hand into a recipe, a short missing-items list, and a repeatable Knowledge note for next time.",
        prompt: "Find a vegetarian dinner for two using chickpeas, spinach, and rice, ready in about 25 minutes. Show a recipe source, what else I need, and a practical step order.",
        screenshot: "/screenshots/usecase-cooking.png",
        screenshot_alt: "Live Chana masala recipe page beside a 25-minute Chickpea and Spinach Rice note in Vmux Desktop",
        steps: [
            (
                "Start with what you have",
                "List ingredients, time limit, and equipment—or pull dietary notes from Knowledge.",
            ),
            (
                "Open the live recipe",
                "Keep the source page beside the Session to scale portions or swap items.",
            ),
            (
                "List only missing items",
                "Build a compact shopping list you can reuse across weekly meal Sessions.",
            ),
            (
                "Save your adapted version",
                "Keep timing tweaks and substitutions in Knowledge for next time.",
            ),
        ],
        links: &[
            ("Knowledge", "knowledge", "/features#knowledge"),
            ("Agents", "agents", "/features#agents"),
            ("Browser", "browser", "/features#browser"),
        ],
    },
    CaseItem {
        slug: "make-a-pr",
        icon_slug: "make-a-pr",
        group: CaseGroup::Developers,
        title: "Ship a PR from issue to merge",
        lead: "Move from a Linear issue to an isolated git worktree, native LSP edits, terminal checks, and GitHub PR review in one window.",
        prompt: "Take VMX-391 from Linear, create a clean git worktree, implement the fix with regression tests, run cargo test, and open a GitHub PR with the diff summary.",
        screenshot: "/screenshots/usecase-make-a-pr.png",
        screenshot_alt: "Vmux Desktop showing live web preview beside Rust Code Editor and Terminal running cargo test",
        steps: [
            (
                "Pick up the issue & reproduce",
                "Open Linear and the running app in Browser right next to your Session.",
            ),
            (
                "Work in an isolated worktree",
                "Branch cleanly and edit with native LSP diagnostics and inline Git diffs.",
            ),
            (
                "Run checks with approvals",
                "Execute tests in persistent local PTYs while approving agent tool calls.",
            ),
            (
                "Push PR & follow GitHub CI",
                "Open the PR, watch CI checks in Browser, and land without switching windows.",
            ),
        ],
        links: &[
            ("Code & Git", "code-and-git", "/features#code-and-git"),
            ("Terminal & VM", "terminal", "/features#terminal-vm"),
            ("Projects & Sessions", "workspace", "/features#workspace"),
        ],
    },
    CaseItem {
        slug: "containers",
        icon_slug: "containers",
        group: CaseGroup::Developers,
        title: "Run local containers & services",
        lead: "Boot an Apple Silicon Linux VM, inspect Compose groups, stream logs, and test localhost endpoints beside your agent.",
        prompt: "Start the local Postgres and Redis Compose stack, check container health and logs, and verify the API health endpoint in the browser.",
        screenshot: "/screenshots/containers-vm.png",
        screenshot_alt: "Built-in Apple Silicon Linux VM and Docker containers workspace in Vmux Desktop",
        steps: [
            (
                "Start the Linux VM",
                "Run Docker natively on Apple Silicon without external container tools.",
            ),
            (
                "Inspect Compose groups",
                "View container status, forwarded ports, and streaming service logs.",
            ),
            (
                "Verify live endpoints",
                "Open forwarded localhost routes in Browser right next to container logs.",
            ),
            (
                "Debug with an agent",
                "Share failing logs and HTTP responses directly inside a Session.",
            ),
        ],
        links: &[
            ("VM & Docker", "containers", "/features#terminal-vm"),
            ("Code & Git", "code-and-git", "/features#code-and-git"),
            ("Layout", "layout", "/features#layout"),
        ],
    },
    CaseItem {
        slug: "extend-vmux",
        icon_slug: "feature-development",
        group: CaseGroup::Developers,
        title: "Extend Vmux or build a custom app",
        lead: "Add custom workflows and MCP tools to Vmux with feature.ron, or build standalone Rust apps on the MIT / Apache-2.0 Vmux SDK.",
        prompt: "Create a feature.ron workflow for /changelog that reads merged PRs, writes release notes to Knowledge, and exposes a typed MCP tool.",
        screenshot: "/screenshots/code-and-git.png",
        screenshot_alt: "Vmux Code Editor showing Rust and ECS code beside Git status",
        steps: [
            (
                "Declare a feature.ron plugin",
                "Register custom pages, slash workflows, browser toolbar actions, and MCP tools.",
            ),
            (
                "Or scaffold with vmux new",
                "Generate a standalone Desktop, Web, TUI, Mobile, or Service Rust app.",
            ),
            (
                "Iterate with vmux serve",
                "Hot-reload Dioxus UI and Tailwind CSS backed by Bevy ECS.",
            ),
            (
                "Bundle or open a PR",
                "Package native artifacts with vmux bundle or ship a Vmux feature PR.",
            ),
        ],
        links: &[
            (
                "Extend Vmux",
                "feature-development",
                "/framework#extend-vmux",
            ),
            (
                "Framework quickstart",
                "framework-quickstart",
                "/framework#quickstart",
            ),
            (
                "Runnable examples",
                "framework-examples",
                "/framework#examples",
            ),
        ],
    },
];

#[component]
pub fn UseCases() -> Element {
    let mut filter = use_signal(|| Option::<CaseGroup>::None);
    let mut active_slug = use_signal(|| USE_CASES[0].slug.to_string());
    use_section_spy("[data-use-case]", active_slug);
    let selected = filter();
    let current_slug = active_slug();
    let visible: Vec<&'static CaseItem> = USE_CASES
        .iter()
        .filter(|item| selected.is_none_or(|group| item.group == group))
        .collect();

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"uc-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"uc-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"uc-subtitle\")}"
                        }
                        div { class: "mt-7 flex flex-wrap items-center gap-2",
                            button {
                                r#type: "button",
                                class: if selected.is_none() {
                                    "cursor-pointer rounded-full border border-primary/50 bg-primary/15 px-3.5 py-1.5 text-xs font-medium text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-primary/60 sm:text-sm"
                                } else {
                                    "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-primary/60 sm:text-sm"
                                },
                                onclick: move |_| filter.set(None),
                                "{t(\"uc-all\")} ({USE_CASES.len()})"
                            }
                            for group in CaseGroup::ALL {
                                button {
                                    r#type: "button",
                                    class: if selected == Some(*group) {
                                        "cursor-pointer rounded-full border border-primary/50 bg-primary/15 px-3.5 py-1.5 text-xs font-medium text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-primary/60 sm:text-sm"
                                    } else {
                                        "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-primary/60 sm:text-sm"
                                    },
                                    onclick: move |_| filter.set(Some(*group)),
                                    "{t(group.label())}"
                                }
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Use case categories",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            for group in CaseGroup::ALL {
                                div { class: "mb-6 last:mb-0",
                                    button {
                                        r#type: "button",
                                        class: if selected == Some(*group) {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between text-left font-mono text-[11px] uppercase tracking-[0.14em] text-link focus:outline-none"
                                        } else {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between text-left font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint hover:text-text focus:outline-none"
                                        },
                                        onclick: move |_| {
                                            if filter() == Some(*group) {
                                                filter.set(None);
                                            } else {
                                                filter.set(Some(*group));
                                            }
                                        },
                                        "{t(group.label())}"
                                    }
                                    ul { class: "space-y-0.5",
                                        for case in USE_CASES.iter().filter(|item| item.group == *group) {
                                            li {
                                                a {
                                                    class: if current_slug == case.slug {
                                                        SIDEBAR_LINK_ACTIVE
                                                    } else {
                                                        SIDEBAR_LINK_IDLE
                                                    },
                                                    href: "#{case.slug}",
                                                    onclick: move |_| {
                                                        active_slug.set(case.slug.to_string());
                                                        if filter().is_some_and(|active| active != case.group) {
                                                            filter.set(None);
                                                        }
                                                    },
                                                    DocIcon { slug: case.icon_slug.to_string() }
                                                    span { class: "truncate", "{case.title}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "divide-y divide-border",
                        for case in visible {
                            CaseSection {
                                slug: case.slug.to_string(),
                                title: case.title.to_string(),
                                lead: case.lead.to_string(),
                                prompt: case.prompt.to_string(),
                                screenshot: case.screenshot.to_string(),
                                screenshot_alt: case.screenshot_alt.to_string(),
                                steps: case
                                    .steps
                                    .iter()
                                    .map(|(head, detail)| ((*head).to_string(), (*detail).to_string()))
                                    .collect(),
                                links: case
                                    .links
                                    .iter()
                                    .map(|(label, icon, href)| {
                                        ((*label).to_string(), (*icon).to_string(), (*href).to_string())
                                    })
                                    .collect(),
                            }
                        }
                    }
                }
                ClosingCta {}
            }
            SiteFooter {}
        }
    }
}

const PR_VIDEO_ID: &str = "usecase-make-a-pr-video";
const PR_CHAPTER_STARTS: &[f64] = &[0.0, 5.5, 11.0, 16.0];

#[component]
fn CaseSection(
    slug: String,
    title: String,
    lead: String,
    prompt: String,
    screenshot: String,
    screenshot_alt: String,
    steps: Vec<(String, String)>,
    links: Vec<(String, String, String)>,
) -> Element {
    let has_video = slug == "make-a-pr";
    let mut active_step = use_signal(|| 0usize);
    let mut step_progress = use_signal(|| 0.0f64);
    if has_video {
        use_video_chapters(PR_VIDEO_ID, PR_CHAPTER_STARTS, active_step, step_progress);
    }
    let current = active_step().min(steps.len().saturating_sub(1));
    let progress_pct = if has_video {
        (step_progress() * 100.0).clamp(0.0, 100.0)
    } else {
        100.0
    };

    rsx! {
        section { id: "{slug}", "data-use-case": "{slug}", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "{lead}"
            }

            div { class: "mt-5 flex items-center justify-between gap-3 rounded-xl border border-border bg-code-bg px-4 py-2.5",
                p { class: "min-w-0 truncate font-mono text-xs text-text sm:text-sm",
                    "“{prompt}”"
                }
                div { class: "flex shrink-0 items-center gap-2",
                    TryInVmuxButton { prompt: prompt.clone() }
                    CopyButton {
                        text: prompt.clone(),
                        toast_message: "Prompt copied".to_string(),
                    }
                }
            }

            div { class: "mt-5 overflow-hidden rounded-xl border border-border-strong bg-surface",
                if has_video {
                    video {
                        id: PR_VIDEO_ID,
                        class: "block h-auto w-full bg-black",
                        src: "/vmux-demo.mp4",
                        poster: "{screenshot}",
                        controls: true,
                        autoplay: true,
                        muted: true,
                        r#loop: true,
                        playsinline: true,
                        preload: "auto",
                        aria_label: "{screenshot_alt}",
                    }
                } else {
                    img {
                        src: "{screenshot}",
                        alt: "{screenshot_alt}",
                        loading: "lazy",
                        class: "block h-auto w-full bg-bg",
                    }
                }
                div { class: "scrollbar-hidden flex overflow-x-auto divide-x divide-border border-t border-border",
                    for (idx, (head, detail)) in steps.into_iter().enumerate() {
                        button {
                            r#type: "button",
                            aria_pressed: if idx == current { "true" } else { "false" },
                            class: if idx == current {
                                "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 bg-white/[0.045] px-4 py-3.5 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                            } else {
                                "relative flex min-w-[12.5rem] flex-1 cursor-pointer flex-col gap-1 px-4 py-3.5 text-left transition-colors duration-150 hover:bg-white/[0.025] focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                            },
                            onclick: move |_| {
                                active_step.set(idx);
                                if has_video {
                                    step_progress.set(0.0);
                                    let sec = PR_CHAPTER_STARTS.get(idx).copied().unwrap_or(0.0);
                                    seek_video(PR_VIDEO_ID, sec);
                                }
                            },
                            if idx == current {
                                span {
                                    aria_hidden: "true",
                                    class: "pointer-events-none absolute left-0 top-0 h-[2px] bg-[linear-gradient(90deg,var(--primary-action-start),var(--primary-action-middle),var(--primary-action-end))] transition-[width] duration-150",
                                    style: "width: {progress_pct:.1}%",
                                }
                            }
                            span { class: if idx == current { "font-mono text-[11px] text-link" } else { "font-mono text-[11px] text-text-faint" },
                                "0{idx + 1}"
                            }
                            p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                "{head}"
                            }
                            p { class: "text-xs leading-relaxed text-text-muted",
                                "{detail}"
                            }
                        }
                    }
                }
            }

            div { class: "mt-4 flex flex-wrap gap-x-5 gap-y-2 text-sm",
                for (label, icon, href) in links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                        href: "{href}",
                        DocIcon { slug: icon }
                        "{label}"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
            }
        }
    }
}

#[component]
fn TryInVmuxButton(prompt: String) -> Element {
    let toast = use_toast();
    let deep_link = format!("vmux://run?prompt={}", percent_encode(&prompt));
    rsx! {
        button {
            r#type: "button",
            class: "action-spring inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-full border border-primary/40 bg-primary/15 px-2.5 py-0.5 font-sans text-xs font-medium text-text hover:border-primary/70 hover:bg-primary/25 focus:outline-none focus-visible:ring-1 focus-visible:ring-primary/60 active:scale-[0.96]",
            onclick: move |_| {
                if !open_vmux_deep_link(&deep_link) {
                    toast.info(
                        "Opening in Vmux".to_string(),
                        ToastOptions::new()
                            .description("Need the desktop app? Click Download for macOS."),
                    );
                }
            },
            "Try in Vmux →"
        }
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            let digits = b"0123456789ABCDEF";
            out.push(digits[(byte >> 4) as usize] as char);
            out.push(digits[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

#[component]
fn ClosingCta() -> Element {
    rsx! {
        section { class: "border-t border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-6 px-6 py-16 sm:flex-row sm:items-center sm:justify-between sm:py-20",
                div { class: "max-w-xl",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"uc-closing-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"uc-closing-title\")}"
                    }
                }
                div { class: "flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                        to: Route::FeaturesPage {},
                        "{t(\"nav-features\")} →"
                    }
                }
            }
        }
    }
}
