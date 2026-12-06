use dioxus::prelude::*;

use crate::Route;
use crate::hooks::{seek_video, use_section_spy, use_video_chapters};
use crate::i18n::t;
use crate::icons::DocIcon;
use crate::site::{CopyButton, DownloadButton, SiteFooter, SiteNav};

#[derive(Clone, Copy, PartialEq, Eq)]
enum FeatureGroup {
    Workspace,
    Agents,
    Tools,
}

impl FeatureGroup {
    const ALL: &'static [Self] = &[Self::Workspace, Self::Agents, Self::Tools];

    const fn label(self) -> &'static str {
        match self {
            Self::Workspace => "features-group-workspace",
            Self::Agents => "features-group-agents",
            Self::Tools => "features-group-tools",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum FeatureStage {
    StepScreenshots(&'static [(&'static str, &'static str)]),
    ChapterVideo {
        video_id: &'static str,
        poster: &'static str,
        alt: &'static str,
        starts: &'static [f64],
    },
}

struct FeatureItem {
    slug: &'static str,
    icon_slug: &'static str,
    group: FeatureGroup,
    title: &'static str,
    lead: &'static str,
    command: Option<&'static str>,
    steps: [(&'static str, &'static str); 4],
    links: &'static [(&'static str, &'static str)],
    stage: FeatureStage,
}

const CODE_VIDEO_STARTS: &[f64] = &[0.0, 5.0, 10.0, 15.0];

const FEATURES: &[FeatureItem] = &[
    FeatureItem {
        slug: "layout",
        icon_slug: "layout",
        group: FeatureGroup::Workspace,
        title: "Spaces, Stacks & Split Panes",
        lead: "Organize every task into Spaces, group related tabs into Stacks, and place Browser, Knowledge, and Agents side by side.",
        command: None,
        steps: [
            (
                "Separate contexts with Spaces",
                "Switch between Personal, Work, or per-project Spaces without losing open tabs.",
            ),
            (
                "Group tabs into Stacks",
                "Keep a browser page, note, and terminal together as one task Stack in the sidebar.",
            ),
            (
                "Split panes side by side",
                "View a live website next to your Session or Knowledge note instead of alt-tabbing.",
            ),
            (
                "Jump anywhere from Command Bar",
                "Open URLs, files, notes, or slash workflows from one keyboard bar.",
            ),
        ],
        links: &[
            ("Layout", "layout"),
            ("Projects & Sessions", "workspace"),
            ("Bookmarks", "bookmarks"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/layout-panes.png",
                "Vmux workspace showing Spaces, Stacks, and split panes side by side",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Vmux task Stack grouping Browser, Knowledge notes, and Git status",
            ),
            (
                "/screenshots/browser-shared.png",
                "Side-by-side split panes with Chromium browser and workspace tools",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Projects and Sessions view organized by workspace task",
            ),
        ]),
    },
    FeatureItem {
        slug: "browser",
        icon_slug: "browser",
        group: FeatureGroup::Workspace,
        title: "Chromium Browser & Agent Toolbar",
        lead: "A real Chromium browser with per-pane history, shared page context for agents, and a one-click workflow menu right in the address bar.",
        command: Some("/note Summarize this page with references and save to Knowledge"),
        steps: [
            (
                "Real Chromium panes",
                "Browse live websites, sign in normally, and keep independent history per split pane.",
            ),
            (
                "Shared page context",
                "Agents inspect the exact page you are looking at without copy-pasting.",
            ),
            (
                "One-click toolbar workflows",
                "Open the agent menu next to Bookmark to pick tools and run one-shot page tasks.",
            ),
            (
                "Pins & bookmark folders",
                "Pin daily tools to the sidebar and organize sources into folders.",
            ),
        ],
        links: &[
            ("Browser", "browser"),
            ("Bookmarks", "bookmarks"),
            ("Start with Vmux", "getting-things-done"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/browser-shared.png",
                "Real Chromium browser pane running side by side inside Vmux",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Browser page paired with live Knowledge notes in the same window",
            ),
            (
                "/screenshots/usecase-shopping.png",
                "Live product page beside a structured comparison note",
            ),
            (
                "/screenshots/layout-panes.png",
                "Pinned sites, bookmark folders, and Stacks in the Vmux sidebar",
            ),
        ]),
    },
    FeatureItem {
        slug: "knowledge",
        icon_slug: "knowledge",
        group: FeatureGroup::Workspace,
        title: "3-Tier Knowledge Notes",
        lead: "Save structured Markdown notes that agents index cheaply and read only the exact section they need on demand.",
        command: None,
        steps: [
            (
                "Tier 0: Compact index",
                "list_knowledge returns paths, titles, tags, and summaries without flooding context.",
            ),
            (
                "Tier 1: Heading outline",
                "outline_knowledge exposes frontmatter and heading ranges before reading a single paragraph.",
            ),
            (
                "Tier 2: Section-only reads",
                "read_knowledge(section) loads only the specific heading needed for the current step.",
            ),
            (
                "Live incremental patching",
                "patch_knowledge updates one section in place and reveals the note right beside your browser.",
            ),
        ],
        links: &[
            ("Knowledge", "knowledge"),
            ("Browser", "browser"),
            ("Agents", "agents"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/workspace-overview.png",
                "Markdown Knowledge note open beside a live Chromium browser pane",
            ),
            (
                "/screenshots/usecase-shopping.png",
                "Structured laptop comparison note built incrementally in Knowledge",
            ),
            (
                "/screenshots/usecase-flight.png",
                "Travel shortlist note maintained beside live flight search results",
            ),
            (
                "/screenshots/usecase-cooking.png",
                "Adapted recipe and missing-items note stored in Knowledge",
            ),
        ]),
    },
    FeatureItem {
        slug: "remote",
        icon_slug: "remote",
        group: FeatureGroup::Workspace,
        title: "Remote Access & iOS Companion",
        lead: "Check running Sessions and approve agent tool calls from your iPhone over an end-to-end encrypted QUIC relay that stores zero content.",
        command: None,
        steps: [
            (
                "Pair with a QR code",
                "Link your desktop workspace to the Vmux iOS app in seconds.",
            ),
            (
                "End-to-end encrypted QUIC",
                "Traffic stays encrypted between your devices; the relay never sees or persists prompts.",
            ),
            (
                "Approve tools on the go",
                "Review diffs and unblock waiting agent tool calls from your phone.",
            ),
            (
                "Local-first by default",
                "All files, notes, and history remain on your Mac.",
            ),
        ],
        links: &[("Remote access", "remote"), ("Agents", "agents")],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/remote-iphone.png",
                "Vmux iOS companion connected to a running desktop Session",
            ),
            (
                "/screenshots/agents-approval.png",
                "Tool approval workflow mirrored safely over encrypted QUIC",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Active Sessions visible from desktop and iOS companion",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Local-first desktop workspace synced on demand",
            ),
        ]),
    },
    FeatureItem {
        slug: "agents",
        icon_slug: "agents",
        group: FeatureGroup::Agents,
        title: "Any ACP Agent & Explicit Approvals",
        lead: "Connect Claude, Codex, Gemini, or any local ACP agent in persistent Sessions where every write or shell tool asks before running.",
        command: None,
        steps: [
            (
                "Zero vendor lock-in",
                "Switch between Claude, Codex, Gemini, OpenCode, or local models per Session.",
            ),
            (
                "Explicit tool approvals",
                "Inspect exact shell commands and file edits before approving execution.",
            ),
            (
                "Permissionless read-only memory",
                "Agents search, outline, and read Knowledge notes without interrupting your flow.",
            ),
            (
                "Persistent task Sessions",
                "Resume conversations across restarts with full history, files, and browser context.",
            ),
        ],
        links: &[
            ("Agents", "agents"),
            ("Projects & Sessions", "workspace"),
            ("Knowledge", "knowledge"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/agents-approval.png",
                "ACP agent session showing explicit tool approval prompt",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Persistent Sessions tied to workspace projects and tasks",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Agent reading page context and writing structured notes",
            ),
            (
                "/screenshots/usecase-make-a-pr.png",
                "Agent working alongside Code editor and Terminal in one window",
            ),
        ]),
    },
    FeatureItem {
        slug: "code-and-git",
        icon_slug: "code-and-git",
        group: FeatureGroup::Tools,
        title: "Code Editor, Git & Worktrees",
        lead: "Edit large Rust and TypeScript repos with native LSP diagnostics, inline Git diffs, Vim bindings, and clean per-task worktrees.",
        command: Some("vmux setup"),
        steps: [
            (
                "Reproduce live in Chromium",
                "Inspect localhost previews and docs right beside your editor.",
            ),
            (
                "Isolated Git worktrees",
                "Branch per task without stashing or interrupting other active sessions.",
            ),
            (
                "Native LSP & inline diffs",
                "Jump to symbols, read diagnostics, and review hunks without Electron overhead.",
            ),
            (
                "Ship verified PRs",
                "Run checks in local PTYs and push directly from the same window.",
            ),
        ],
        links: &[
            ("Code & Git", "code-and-git"),
            ("Terminal", "terminal"),
            ("Getting started (DX)", "getting-started"),
        ],
        stage: FeatureStage::ChapterVideo {
            video_id: "features-code-git-video",
            poster: "/screenshots/code-and-git.png",
            alt: "Vmux Code Editor, Git diff, Terminal, and Browser working together",
            starts: CODE_VIDEO_STARTS,
        },
    },
    FeatureItem {
        slug: "terminal-vm",
        icon_slug: "containers",
        group: FeatureGroup::Tools,
        title: "Terminal & Built-in Linux VM",
        lead: "Run persistent native PTYs and an integrated Apple Silicon Linux VM with Docker Compose and automatic localhost port forwarding.",
        command: Some("docker compose up -d && docker compose logs -f"),
        steps: [
            (
                "Persistent local PTYs",
                "Keep shells running across splits and linked to their project worktree.",
            ),
            (
                "Built-in Apple Silicon VM",
                "Boot Linux containers natively without external Docker Desktop apps.",
            ),
            (
                "Live Compose logs",
                "Stream container stdout and inspect service health next to your code.",
            ),
            (
                "Automatic port forwarding",
                "Open forwarded localhost endpoints straight in Vmux Browser.",
            ),
        ],
        links: &[
            ("VM & Docker", "containers"),
            ("Terminal", "terminal"),
            ("Code & Git", "code-and-git"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/containers-vm.png",
                "Integrated Apple Silicon Linux VM and Docker Compose manager in Vmux",
            ),
            (
                "/screenshots/usecase-make-a-pr.png",
                "Persistent local terminal running cargo test beside Browser and Code",
            ),
            (
                "/screenshots/code-and-git.png",
                "Code editor and Git view alongside container services",
            ),
            (
                "/screenshots/browser-shared.png",
                "Forwarded localhost app preview verified directly in Chromium",
            ),
        ]),
    },
];

#[component]
pub fn Features() -> Element {
    let mut filter = use_signal(|| Option::<FeatureGroup>::None);
    let mut active_slug = use_signal(|| FEATURES[0].slug.to_string());
    use_section_spy("[data-feature]", active_slug);
    let selected = filter();
    let current_slug = active_slug();
    let visible: Vec<&'static FeatureItem> = FEATURES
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
                            "{t(\"features-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"features-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"features-subtitle\")}"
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
                                "{t(\"uc-all\")} ({FEATURES.len()})"
                            }
                            for group in FeatureGroup::ALL {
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
                            aria_label: "Feature categories",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            for group in FeatureGroup::ALL {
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
                                        for item in FEATURES.iter().filter(|entry| entry.group == *group) {
                                            li {
                                                a {
                                                    class: if current_slug == item.slug {
                                                        "group flex items-center gap-2 rounded-r-md border-l-2 border-primary bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_18%,transparent),color-mix(in_oklab,var(--primary-action-middle)_18%,transparent),color-mix(in_oklab,var(--primary-action-end)_18%,transparent))] py-1.5 pl-2.5 pr-2 text-sm font-medium text-text no-underline"
                                                    } else {
                                                        "group flex items-center gap-2 rounded-r-md border-l-2 border-transparent py-1.5 pl-2.5 pr-2 text-sm text-text-muted no-underline hover:border-border-strong hover:bg-surface/70 hover:text-text"
                                                    },
                                                    href: "#{item.slug}",
                                                    onclick: move |_| {
                                                        active_slug.set(item.slug.to_string());
                                                        if filter().is_some_and(|active| active != item.group) {
                                                            filter.set(None);
                                                        }
                                                    },
                                                    DocIcon { slug: item.icon_slug.to_string() }
                                                    span { class: "truncate", "{item.title}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "divide-y divide-border",
                        for item in visible {
                            FeatureSection {
                                slug: item.slug.to_string(),
                                title: item.title.to_string(),
                                lead: item.lead.to_string(),
                                command: item.command.map(str::to_string),
                                steps: item
                                    .steps
                                    .iter()
                                    .map(|(head, detail)| ((*head).to_string(), (*detail).to_string()))
                                    .collect(),
                                links: item
                                    .links
                                    .iter()
                                    .map(|(label, target)| ((*label).to_string(), (*target).to_string()))
                                    .collect(),
                                stage: item.stage,
                            }
                        }
                    }
                }
                FeaturesClosingCta {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn FeatureSection(
    slug: String,
    title: String,
    lead: String,
    command: Option<String>,
    steps: Vec<(String, String)>,
    links: Vec<(String, String)>,
    stage: FeatureStage,
) -> Element {
    let mut active_step = use_signal(|| 0usize);
    let mut step_progress = use_signal(|| 0.0f64);
    if let FeatureStage::ChapterVideo {
        video_id, starts, ..
    } = stage
    {
        use_video_chapters(video_id, starts, active_step, step_progress);
    }
    let current = active_step().min(steps.len().saturating_sub(1));
    let progress_pct = match stage {
        FeatureStage::ChapterVideo { .. } => (step_progress() * 100.0).clamp(0.0, 100.0),
        FeatureStage::StepScreenshots(_) => 100.0,
    };

    rsx! {
        section { id: "{slug}", "data-feature": "{slug}", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "{lead}"
            }

            if let Some(cmd) = command {
                div { class: "mt-5 flex items-center justify-between gap-3 rounded-xl border border-border bg-code-bg px-4 py-2.5",
                    code { class: "min-w-0 truncate font-mono text-xs text-text sm:text-sm",
                        "{cmd}"
                    }
                    CopyButton {
                        text: cmd,
                        toast_message: "Command copied".to_string(),
                    }
                }
            }

            div { class: "mt-5 overflow-hidden rounded-xl border border-border-strong bg-surface",
                match stage {
                    FeatureStage::ChapterVideo { video_id, poster, alt, .. } => rsx! {
                        video {
                            id: "{video_id}",
                            class: "block h-auto w-full bg-black",
                            src: "/vmux-demo.mp4",
                            poster: "{poster}",
                            controls: true,
                            autoplay: true,
                            muted: true,
                            r#loop: true,
                            playsinline: true,
                            preload: "auto",
                            aria_label: "{alt}",
                        }
                    },
                    FeatureStage::StepScreenshots(frames) => {
                        let (src, alt) = frames
                            .get(current)
                            .or_else(|| frames.first())
                            .copied()
                            .unwrap_or(("/screenshots/workspace-overview.png", "Vmux workspace"));
                        rsx! {
                            img {
                                key: "{src}",
                                src: "{src}",
                                alt: "{alt}",
                                loading: "lazy",
                                class: "block h-auto w-full bg-bg",
                            }
                        }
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
                                if let FeatureStage::ChapterVideo {
                                    video_id, starts, ..
                                } = stage
                                {
                                    step_progress.set(0.0);
                                    let sec = starts.get(idx).copied().unwrap_or(0.0);
                                    seek_video(video_id, sec);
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
fn FeaturesClosingCta() -> Element {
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
                        to: Route::UseCasesPage {},
                        "{t(\"nav-use-cases\")} →"
                    }
                }
            }
        }
    }
}
