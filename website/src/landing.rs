use dioxus::prelude::*;

use crate::Route;
use crate::hooks::{seek_video, use_scroll_story, use_video_chapters};
use crate::i18n::t;
use crate::icons::DocIcon;
use crate::markdown;
use crate::site::{CopyButton, DownloadButton, InstallCommand, SiteFooter, SiteNav};

const CLI_SNIPPET: &str =
    "vmux new my_app --template desktop\ncd my_app && vmux serve\nvmux bundle --platform macos";

#[derive(Clone, PartialEq)]
struct PillarStepData {
    head: String,
    detail: String,
    screenshot: String,
    screenshot_alt: String,
}

struct PillarStep {
    head: &'static str,
    detail: &'static str,
    screenshot: &'static str,
    screenshot_alt: &'static str,
}

struct Pillar {
    index: &'static str,
    label: &'static str,
    title: &'static str,
    body: &'static str,
    steps: [PillarStep; 3],
    links: &'static [(&'static str, &'static str, &'static str)],
}

const PILLARS: &[Pillar] = &[
    Pillar {
        index: "01",
        label: "Browser",
        title: "A real Chromium browser built for side-by-side work",
        body: "Open live web pages, compare sources, keep bookmarks and reusable notes, and let agents see the exact pages on screen—from travel and research to localhost previews.",
        steps: [
            PillarStep {
                head: "Open live sites",
                detail: "Browse, split panes, and keep independent per-pane history.",
                screenshot: "/screenshots/usecase-flight.png",
                screenshot_alt: "Live Lisbon travel guide beside a Paris-to-Lisbon flight comparison shortlist in Vmux Desktop",
            },
            PillarStep {
                head: "Share page context",
                detail: "Agents inspect the exact Chromium view you are looking at.",
                screenshot: "/screenshots/browser-shared.png",
                screenshot_alt: "Live Chromium web page opened right beside an active Vmux agent session",
            },
            PillarStep {
                head: "Keep what matters",
                detail: "Save sources to Bookmarks and reusable summaries to Knowledge.",
                screenshot: "/screenshots/workspace-overview.png",
                screenshot_alt: "Browser, Sessions, and Knowledge notes side by side in one Vmux workspace",
            },
        ],
        links: &[
            ("Browser", "browser", "/features#browser"),
            ("Layout", "layout", "/features#layout"),
            ("Bookmarks", "bookmarks", "/features#bookmarks"),
            ("Knowledge", "knowledge", "/features#knowledge"),
        ],
    },
    Pillar {
        index: "02",
        label: "Agent",
        title: "Bring any ACP agent without lock-in",
        body: "Run Claude, Codex, Gemini, or custom ACP agents in persistent Sessions with explicit tool approvals, live browser context, and full visibility into every step.",
        steps: [
            PillarStep {
                head: "Prompt any ACP agent",
                detail: "Pick the right assistant per Session or Project with zero vendor lock-in.",
                screenshot: "/screenshots/projects-sessions.png",
                screenshot_alt: "Persistent ACP agent Sessions organized alongside Projects in Vmux Desktop",
            },
            PillarStep {
                head: "Approve tool calls",
                detail: "Review sensitive actions explicitly before they run.",
                screenshot: "/screenshots/agents-approval.png",
                screenshot_alt: "ACP agent Session with explicit tool call approval controls in Vmux Desktop",
            },
            PillarStep {
                head: "Steer live results",
                detail: "Follow edits, diffs, and browser pages side by side in real time.",
                screenshot: "/screenshots/usecase-shopping.png",
                screenshot_alt: "Live browser research and structured comparison steered side by side in Vmux Desktop",
            },
        ],
        links: &[
            ("Agents", "agents", "/features#agents"),
            ("Projects & Sessions", "workspace", "/features#workspace"),
            ("Layout", "layout", "/features#layout"),
        ],
    },
    Pillar {
        index: "03",
        label: "Harness",
        title: "Tools built around your work—starting with code",
        body: "A harness gives you and your agent the real tools for the job. Programming comes first—editor, terminal, Git, and Docker VMs—on an open workspace built to expand to video creators, photographers, office work, home cooking, travel planning, and whatever people need.",
        steps: [
            PillarStep {
                head: "Programming first",
                detail: "Native Code editor, Git diffs, local terminals, and built-in Docker VMs ready today.",
                screenshot: "/screenshots/usecase-make-a-pr.png",
                screenshot_alt: "Vmux Desktop showing live web preview, Rust Code Editor, and Terminal running cargo test",
            },
            PillarStep {
                head: "Everyday & creative tasks",
                detail: "Notes, bookmarks, trip & hotel planning, shopping comparisons, and recipes right beside the live web.",
                screenshot: "/screenshots/usecase-cooking.png",
                screenshot_alt: "Live recipe reference beside a 25-minute dinner plan and step order in Vmux Desktop",
            },
            PillarStep {
                head: "Built to expand",
                detail: "An open plugin harness designed to grow for video editors, photographers, office workflows, and custom tools.",
                screenshot: "/screenshots/containers-vm.png",
                screenshot_alt: "Built-in Apple Silicon Linux VM and Docker container workspace in Vmux Desktop",
            },
        ],
        links: &[
            ("Code & Git", "code-and-git", "/features#code-and-git"),
            ("Terminal & VM", "containers", "/features#terminal-vm"),
            ("Remote access", "remote", "/features#remote"),
        ],
    },
];

const ACP_AGENTS: &[(&str, &str)] = &[
    ("Claude", "claude-color.svg"),
    ("Codex", "codex-color.svg"),
    ("Gemini", "gemini-color.svg"),
    ("Mistral", "mistral-color.svg"),
    ("GitHub Copilot", "githubcopilot.svg"),
    ("OpenCode", "opencode.svg"),
    ("Goose", "goose.svg"),
    ("Cline", "cline.svg"),
    ("Cursor", "cursor.svg"),
    ("Amp", "amp-color.svg"),
    ("Kiro", "kiro-color.svg"),
    ("Ollama", "ollama.svg"),
];

#[component]
pub fn Landing() -> Element {
    let active_chapter = use_signal(|| 0usize);
    use_scroll_story(active_chapter);

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                Hero {}
                Capabilities { active_chapter }
                UseCases {}
                FrameworkSection {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn Hero() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 pb-20 pt-14 sm:pb-28 sm:pt-20",
                p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                    "{t(\"hero-kicker\")}"
                }
                h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "{t(\"hero-title\")}"
                }
                p { class: "mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    "{t(\"hero-subtitle\")}"
                }
                div { class: "mt-8 flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    InstallCommand {}
                    Link {
                        class: "action-spring group inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-sm text-text-muted no-underline hover:bg-white/[0.05] hover:text-text active:scale-[0.97]",
                        to: Route::FeaturesPage {},
                        "{t(\"nav-features\")}"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
                DemoFrame {}
            }
        }
    }
}

const HERO_VIDEO_ID: &str = "hero-demo-video";
const HERO_CHAPTER_STARTS: &[f64] = &[0.0, 7.0, 14.0];

struct DemoChapter {
    index: &'static str,
    time: &'static str,
    title: &'static str,
    detail: &'static str,
    start_sec: f64,
}

const HERO_CHAPTERS: &[DemoChapter] = &[
    DemoChapter {
        index: "01",
        time: "0:00",
        title: "Open live workspace",
        detail: "Start with a real Chromium page beside your workspace.",
        start_sec: 0.0,
    },
    DemoChapter {
        index: "02",
        time: "0:07",
        title: "Edit & steer together",
        detail: "Inspect code, diffs, and page context side by side.",
        start_sec: 7.0,
    },
    DemoChapter {
        index: "03",
        time: "0:14",
        title: "Run & verify live",
        detail: "Execute tests and terminal checks right in the same window.",
        start_sec: 14.0,
    },
];

#[component]
fn DemoFrame() -> Element {
    let mut active_step = use_signal(|| 0usize);
    let mut step_progress = use_signal(|| 0.0f64);
    use_video_chapters(
        HERO_VIDEO_ID,
        HERO_CHAPTER_STARTS,
        active_step,
        step_progress,
    );
    let current = active_step();
    let progress_pct = (step_progress() * 100.0).clamp(0.0, 100.0);

    rsx! {
        figure {
            id: "demo",
            class: "mt-12 scroll-mt-24",
            div { class: "overflow-hidden rounded-xl border border-border-strong bg-surface",
                video {
                    id: HERO_VIDEO_ID,
                    class: "block h-auto w-full bg-black",
                    src: "/vmux-demo.mp4",
                    poster: "/vmux-demo.jpg",
                    controls: true,
                    autoplay: true,
                    muted: true,
                    r#loop: true,
                    playsinline: true,
                    preload: "auto",
                    aria_label: "Vmux workspace demo showing Browser, Agent, and Harness",
                }
                div { class: "grid divide-y divide-border border-t border-border sm:grid-cols-3 sm:divide-x sm:divide-y-0",
                    for (idx, chapter) in HERO_CHAPTERS.iter().enumerate() {
                        button {
                            r#type: "button",
                            aria_pressed: if idx == current { "true" } else { "false" },
                            class: if idx == current {
                                "relative flex cursor-pointer flex-col gap-1 bg-white/[0.045] px-5 py-4 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                            } else {
                                "relative flex cursor-pointer flex-col gap-1 px-5 py-4 text-left transition-colors duration-150 hover:bg-white/[0.025] focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                            },
                            onclick: move |_| {
                                active_step.set(idx);
                                step_progress.set(0.0);
                                seek_video(HERO_VIDEO_ID, chapter.start_sec);
                            },
                            if idx == current {
                                span {
                                    aria_hidden: "true",
                                    class: "pointer-events-none absolute left-0 top-0 h-[2px] bg-[linear-gradient(90deg,var(--primary-action-start),var(--primary-action-middle),var(--primary-action-end))] transition-[width] duration-150",
                                    style: "width: {progress_pct:.1}%",
                                }
                            }
                            div { class: "flex items-center justify-between gap-2 font-mono text-[11px] uppercase tracking-[0.12em]",
                                span { class: if idx == current { "text-link" } else { "text-text-faint" },
                                    "{chapter.index}"
                                }
                                span { class: "text-text-faint", "{chapter.time}" }
                            }
                            p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                "{chapter.title}"
                            }
                            p { class: "text-xs leading-relaxed text-text-muted",
                                "{chapter.detail}"
                            }
                        }
                    }
                }
            }
        }
    }
}

fn pillar_steps(pillar: &Pillar) -> Vec<PillarStepData> {
    pillar
        .steps
        .iter()
        .map(|step| PillarStepData {
            head: step.head.to_string(),
            detail: step.detail.to_string(),
            screenshot: step.screenshot.to_string(),
            screenshot_alt: step.screenshot_alt.to_string(),
        })
        .collect()
}

#[component]
fn Capabilities(mut active_chapter: Signal<usize>) -> Element {
    let current = active_chapter().min(PILLARS.len() - 1);
    let active_pillar = &PILLARS[current];

    rsx! {
        section { class: "relative border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 py-20 sm:py-28",
                div { class: "max-w-2xl",
                    p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"layers-kicker\")}"
                    }
                    h2 { class: "mt-3 text-3xl font-semibold tracking-[-0.02em] text-text sm:text-4xl",
                        "{t(\"layers-title\")}"
                    }
                }
                div {
                    "data-story-root": "true",
                    class: "mt-14 grid gap-12 lg:grid-cols-[0.95fr_1.05fr] lg:items-start lg:gap-16 sm:mt-20",
                    div { class: "relative lg:pl-7",
                        div {
                            aria_hidden: "true",
                            class: "hidden lg:block absolute bottom-8 left-0 top-8 w-px bg-border",
                            div {
                                "data-story-rail": "true",
                                class: "story-rail-fill h-full w-full bg-text",
                            }
                        }
                        div { class: "space-y-16 lg:space-y-28",
                            for (idx, pillar) in PILLARS.iter().enumerate() {
                                StoryChapter {
                                    idx,
                                    active: current == idx,
                                    index: pillar.index.to_string(),
                                    label: pillar.label.to_string(),
                                    title: pillar.title.to_string(),
                                    body: pillar.body.to_string(),
                                    steps: pillar_steps(pillar),
                                    links: pillar
                                        .links
                                        .iter()
                                        .map(|(text, slug, href)| {
                                            (text.to_string(), slug.to_string(), href.to_string())
                                        })
                                        .collect(),
                                    on_focus: move |_| active_chapter.set(idx),
                                }
                            }
                        }
                    }
                    div { class: "hidden lg:block lg:sticky lg:top-28",
                        div {
                            "data-story-stage": "true",
                            class: "story-stage-drift",
                            StickyVisualStage {
                                key: "{current}",
                                index: active_pillar.index.to_string(),
                                label: active_pillar.label.to_string(),
                                steps: pillar_steps(active_pillar),
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn StoryChapter(
    idx: usize,
    active: bool,
    index: String,
    label: String,
    title: String,
    body: String,
    steps: Vec<PillarStepData>,
    links: Vec<(String, String, String)>,
    on_focus: EventHandler<()>,
) -> Element {
    let chapter_tone = if active {
        "opacity-100"
    } else {
        "lg:opacity-45 lg:hover:opacity-85"
    };

    rsx! {
        article {
            "data-story-step": "{idx}",
            class: "relative transition-opacity duration-300 {chapter_tone} lg:py-8",
            onmouseenter: move |_| on_focus.call(()),
            p { class: if active { "font-mono text-xs uppercase tracking-[0.14em] text-text" } else { "font-mono text-xs uppercase tracking-[0.14em] text-text-faint" },
                "{index} — {label}"
            }
            h3 { class: "mt-4 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-4 text-base leading-relaxed text-text-muted",
                "{body}"
            }
            if label == "Agent" {
                AcpAgentLogos {}
            }
            div { class: "mt-7 flex flex-wrap gap-x-5 gap-y-2 text-sm",
                for (text, slug, href) in links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                        href: "{href}",
                        DocIcon { slug }
                        "{text}"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
            }
            div { class: "mt-8 lg:hidden",
                StickyVisualStage {
                    index,
                    label,
                    steps,
                }
            }
        }
    }
}

#[component]
fn StickyVisualStage(index: String, label: String, steps: Vec<PillarStepData>) -> Element {
    let _ = (index, label);
    let mut selected = use_signal(|| 0usize);
    let active_idx = selected().min(steps.len().saturating_sub(1));
    let active_step = &steps[active_idx];

    rsx! {
        div { class: "animate-panel-reveal overflow-hidden rounded-xl border border-border bg-surface",
            img {
                key: "{active_step.screenshot}",
                src: "{active_step.screenshot}",
                alt: "{active_step.screenshot_alt}",
                loading: "lazy",
                class: "animate-panel-reveal block h-auto w-full border-b border-border bg-bg",
            }
            ol { class: "m-0 list-none divide-y divide-border",
                for (step_idx, step) in steps.iter().enumerate() {
                    li {
                        button {
                            r#type: "button",
                            aria_pressed: if step_idx == active_idx { "true" } else { "false" },
                            class: if step_idx == active_idx {
                                "flex w-full cursor-pointer items-baseline gap-4 border-l-2 border-primary bg-white/[0.045] px-5 py-3.5 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                            } else {
                                "flex w-full cursor-pointer items-baseline gap-4 border-l-2 border-transparent px-5 py-3.5 text-left transition-colors duration-150 hover:bg-white/[0.025] focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-primary/60"
                            },
                            onclick: move |_| selected.set(step_idx),
                            span {
                                class: if step_idx == active_idx {
                                    "shrink-0 font-mono text-xs font-medium text-link"
                                } else {
                                    "shrink-0 font-mono text-xs text-text-faint"
                                },
                                "0{step_idx + 1}"
                            }
                            div {
                                p {
                                    class: if step_idx == active_idx {
                                        "text-sm font-medium text-text"
                                    } else {
                                        "text-sm font-medium text-text-muted"
                                    },
                                    "{step.head}"
                                }
                                p { class: "mt-0.5 text-xs leading-relaxed text-text-muted", "{step.detail}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AcpAgentLogos() -> Element {
    rsx! {
        div { class: "mt-6 flex flex-wrap items-center gap-2",
            for (name, icon) in ACP_AGENTS {
                span { class: "action-spring inline-flex items-center gap-2 rounded-full border border-border-strong/70 bg-surface/75 px-3 py-1.5 text-xs font-medium text-text backdrop-blur-sm hover:-translate-y-0.5 hover:border-link/50 hover:bg-surface",
                    img {
                        src: "/agents/{icon}",
                        alt: "{name} logo",
                        width: "16",
                        height: "16",
                        class: "h-4 w-4 shrink-0 rounded-[3px] object-contain",
                    }
                    "{name}"
                }
            }
            span { class: "inline-flex items-center rounded-full border border-dashed border-border-strong/70 bg-surface/35 px-3 py-1.5 text-xs text-text-muted",
                "+ any ACP agent"
            }
        }
    }
}

#[component]
fn UseCases() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-6 px-6 py-16 sm:flex-row sm:items-center sm:justify-between sm:py-20",
                div { class: "max-w-xl",
                    p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"usecases-banner-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"usecases-banner-title\")}"
                    }
                    p { class: "mt-2 text-sm leading-relaxed text-text-muted",
                        "{t(\"usecases-banner-body\")}"
                    }
                }
                Link {
                    class: "vmux-primary-action action-spring group inline-flex shrink-0 items-center gap-2 self-start rounded-full px-5 py-2.5 text-sm font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97] sm:self-auto",
                    to: Route::UseCasesPage {},
                    "{t(\"usecases-banner-cta\")}"
                    span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                }
            }
        }
    }
}

#[component]
fn FrameworkSection() -> Element {
    let cli_html = markdown::highlight_code("sh", CLI_SNIPPET);

    rsx! {
        section {
            div { class: "mx-auto grid max-w-6xl gap-10 px-6 py-16 lg:grid-cols-2 lg:items-center sm:py-24",
                div {
                    "data-parallax": "-0.025",
                    class: "parallax-layer",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "For Developers (DX) · Native IDE + Cross-Platform Rust Framework"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "Built for coders today—expanding to every creator next"
                    }
                    p { class: "mt-3 text-sm leading-relaxed text-text-muted sm:text-base",
                        "Full IDE support with LSP, Git diffs, local terminals, Docker VMs, and MIT / Apache-2.0 Rust SDK crates—with dedicated workspaces for video creators, photographers, and office teams up next."
                    }
                    div { class: "mt-6 flex flex-wrap items-center gap-4 text-sm",
                        Link {
                            class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2 font-medium text-text no-underline hover:-translate-y-0.5 hover:border-text-muted hover:bg-surface active:translate-y-0 active:scale-[0.97]",
                            to: Route::FrameworkPage {},
                            "Explore DX & Framework"
                        }
                        a {
                            class: "action-spring group inline-flex items-center gap-1.5 px-2 py-2 text-link no-underline hover:text-link-hover active:scale-[0.98]",
                            href: "/framework#quickstart",
                            "Quickstart guide"
                            span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                        }
                    }
                }
                div {
                    "data-scroll-scale": "true",
                    class: "scroll-scale-card group relative overflow-hidden rounded-xl border border-border bg-code-bg transition-colors duration-200 hover:border-border-strong hover:shadow-[0_12px_36px_rgba(0,0,0,0.45)]",
                    div { class: "flex items-center gap-3 border-b border-border px-4 py-2 font-mono text-xs text-text-faint",
                        span { "terminal" }
                        span { class: "text-border-strong", "·" }
                        span { "vmux_cli" }
                    }
                    div { class: "relative",
                        CopyButton {
                            text: CLI_SNIPPET.to_string(),
                            toast_message: "CLI commands copied".to_string(),
                            overlay: true,
                        }
                        pre { class: "overflow-x-auto p-4",
                            code {
                                class: "font-mono text-xs leading-relaxed sm:text-sm",
                                dangerous_inner_html: "{cli_html}",
                            }
                        }
                    }
                }
            }
        }
    }
}
