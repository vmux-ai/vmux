use dioxus::prelude::*;

use crate::Route;
use crate::hooks::{seek_video, use_section_spy, use_video_chapters};
use crate::i18n::t;
use crate::icons::DocIcon;
use crate::site::{CopyButton, DownloadButton, SiteFooter, SiteNav};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseGroup {
    Developers,
    Knowledge,
    Everyday,
}

impl CaseGroup {
    const ALL: &'static [Self] = &[Self::Developers, Self::Knowledge, Self::Everyday];

    const fn label(self) -> &'static str {
        match self {
            Self::Developers => "uc-group-developers",
            Self::Knowledge => "uc-group-knowledge",
            Self::Everyday => "uc-group-everyday",
        }
    }
}

struct CaseItem {
    slug: &'static str,
    icon_slug: &'static str,
    number: &'static str,
    group: CaseGroup,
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
        icon_slug: "make-a-pr",
        number: "01",
        group: CaseGroup::Developers,
        category: "Developers · Engineering",
        title: "Fix a bug and open a PR",
        lead: "Keep the running app, source files, Git diff, and Terminal test output in one window from reproduction to merge.",
        prompt: "Fix the login button staying disabled after a valid email is entered. Reproduce the issue, make the change on a task branch, add a regression test, and run the project's checks. Show me the diff and the result before publishing it.",
        screenshot: "/screenshots/usecase-make-a-pr.png",
        screenshot_alt: "Vmux Desktop showing live web preview beside Rust Code Editor and Terminal running cargo test",
        caption: "Live web preview, Rust Code editor, and Terminal running git diff and cargo test in one workspace.",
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
        slug: "containers",
        icon_slug: "containers",
        number: "02",
        group: CaseGroup::Developers,
        category: "Developers · VM & Docker",
        title: "Run local containers & services",
        lead: "Boot an Apple Silicon Linux VM, inspect Compose groups, stream logs, and test localhost endpoints beside your agent.",
        prompt: "Start the local Postgres and Redis Compose stack, check container health and logs, and verify the API health endpoint in the browser.",
        screenshot: "/screenshots/containers-vm.png",
        screenshot_alt: "Built-in Apple Silicon Linux VM and Docker containers workspace in Vmux Desktop",
        caption: "Manage Docker Compose services, port forwarding, and live browser checks in the same workspace.",
        steps: [
            (
                "Start the local Linux VM",
                "Launch Docker containers natively without leaving Vmux.",
            ),
            (
                "Inspect Compose groups",
                "View container status, forwarded ports, and streaming service logs.",
            ),
            (
                "Verify live endpoints",
                "Open localhost routes in Browser right next to the container logs.",
            ),
            (
                "Debug with an agent",
                "Share failing logs and browser responses directly in a Session.",
            ),
        ],
        links: &[
            ("VM & Docker", "containers"),
            ("Terminal", "terminal"),
            ("Code & Git", "code-and-git"),
        ],
    },
    CaseItem {
        slug: "web-notes",
        icon_slug: "knowledge",
        number: "03",
        group: CaseGroup::Knowledge,
        category: "Knowledge · Research",
        title: "Turn web pages into Knowledge notes",
        lead: "Analyze long documentation, articles, or papers directly from the browser and save structured Markdown notes with source references.",
        prompt: "/note Analyze this page in one shot with references and save a concise summary with key takeaways in Knowledge.",
        screenshot: "/screenshots/workspace-overview.png",
        screenshot_alt: "Browser, Sessions, and Knowledge notes opened side by side in Vmux Desktop",
        caption: "Capture structured takeaways and source links from any live web page directly into your reusable Knowledge vault.",
        steps: [
            (
                "Read the live page",
                "Open any article, docs site, or paper in Chromium.",
            ),
            (
                "Run /note or the toolbar menu",
                "Trigger one-shot page analysis and choose Knowledge tools.",
            ),
            (
                "Keep source references",
                "Preserve source URLs, headings, and citations in Markdown frontmatter.",
            ),
            (
                "Reuse across Sessions",
                "Search and reference saved Knowledge notes from any future conversation.",
            ),
        ],
        links: &[
            ("Knowledge", "knowledge"),
            ("Browser", "browser"),
            ("Bookmarks", "bookmarks"),
            ("Agents", "agents"),
        ],
    },
    CaseItem {
        slug: "shopping",
        icon_slug: "shopping",
        number: "04",
        group: CaseGroup::Knowledge,
        category: "Knowledge · Shopping",
        title: "Compare purchases before buying",
        lead: "Keep live product pages beside a structured specs table so you compare real prices, shipping, and dealbreakers without tab chaos.",
        prompt: "Compare three 14-inch laptops under 2000 EUR for coding and travel. Include weight, battery life, RAM, and links, and save the shortlist in Knowledge.",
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
        slug: "book-a-flight",
        icon_slug: "book-a-flight",
        number: "05",
        group: CaseGroup::Everyday,
        category: "Everyday · Travel",
        title: "Find and book a flight",
        lead: "Compare routes, baggage rules, and total door-to-door prices beside live airline pages before checking out yourself.",
        prompt: "Find a weekend round-trip flight from Paris to Lisbon next month, nonstop preferred, under 260 EUR with carry-on included. Compare the top 3 options and total prices.",
        screenshot: "/screenshots/usecase-flight.png",
        screenshot_alt: "Live Lisbon travel guide beside a Paris-to-Lisbon flight comparison shortlist in Vmux Desktop",
        caption: "Keep live destination and airline pages open beside a clean flight shortlist with verified baggage totals.",
        steps: [
            (
                "Set dates and constraints",
                "State airports, flexibility, baggage rules, and budget in a fresh Session.",
            ),
            (
                "Keep live results visible",
                "Inspect airline pages beside the agent's comparison so nothing hides behind teaser fares.",
            ),
            (
                "Save trip notes",
                "Store flight options, hotel candidates, and confirmation details in Knowledge.",
            ),
            (
                "Book directly yourself",
                "Review final fare rules and complete payment in your own Chromium pane.",
            ),
        ],
        links: &[
            ("Browser", "browser"),
            ("Bookmarks", "bookmarks"),
            ("Knowledge", "knowledge"),
            ("Start with Vmux", "getting-things-done"),
        ],
    },
    CaseItem {
        slug: "cooking",
        icon_slug: "cooking",
        number: "06",
        group: CaseGroup::Everyday,
        category: "Everyday · Cooking",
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
                                    "cursor-pointer rounded-full border border-primary/50 bg-primary/15 px-3.5 py-1.5 text-xs font-medium text-text sm:text-sm"
                                } else {
                                    "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text sm:text-sm"
                                },
                                onclick: move |_| filter.set(None),
                                "{t(\"uc-all\")} ({USE_CASES.len()})"
                            }
                            for group in CaseGroup::ALL {
                                button {
                                    r#type: "button",
                                    class: if selected == Some(*group) {
                                        "cursor-pointer rounded-full border border-primary/50 bg-primary/15 px-3.5 py-1.5 text-xs font-medium text-text sm:text-sm"
                                    } else {
                                        "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text sm:text-sm"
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
                                            "mb-2 flex w-full cursor-pointer items-center justify-between text-left font-mono text-[11px] uppercase tracking-[0.14em] text-link"
                                        } else {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between text-left font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint hover:text-text"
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
                                                        "group flex items-center gap-2 rounded-r-md border-l-2 border-primary bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_18%,transparent),color-mix(in_oklab,var(--primary-action-middle)_18%,transparent),color-mix(in_oklab,var(--primary-action-end)_18%,transparent))] py-1.5 pl-2.5 pr-2 text-sm font-medium text-text no-underline"
                                                    } else {
                                                        "group flex items-center gap-2 rounded-r-md border-l-2 border-transparent py-1.5 pl-2.5 pr-2 text-sm text-text-muted no-underline hover:border-border-strong hover:bg-surface/70 hover:text-text"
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
    let _ = (number, category, caption);
    let has_video = slug == "make-a-pr";
    let mut active_step = use_signal(|| 0usize);
    let mut step_progress = use_signal(|| 0.0f64);
    if has_video {
        use_video_chapters(
            PR_VIDEO_ID,
            PR_CHAPTER_STARTS,
            active_step,
            step_progress,
        );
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
                CopyButton {
                    text: prompt.clone(),
                    toast_message: "Prompt copied".to_string(),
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
    }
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
                        to: Route::DocsIndex {},
                        "{t(\"hero-read-docs\")}"
                    }
                }
            }
        }
    }
}
