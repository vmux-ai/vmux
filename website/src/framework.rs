use dioxus::prelude::*;

use crate::Route;
use crate::hooks::{seek_video, use_video_chapters};
use crate::i18n::t;
use crate::icons::DocIcon;
use crate::markdown;
use crate::site::{CopyButton, DownloadButton, GITHUB_URL, InstallCommand, SiteFooter, SiteNav};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DxTrack {
    Ide,
    Sdk,
}

impl DxTrack {
    const ALL: &'static [Self] = &[Self::Ide, Self::Sdk];

    const fn label(self) -> &'static str {
        match self {
            Self::Ide => "dx-track-ide-cta",
            Self::Sdk => "dx-track-sdk-cta",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisualStage {
    ChapterVideo,
    Screenshot {
        src: &'static str,
        alt: &'static str,
        caption: &'static str,
    },
    SdkCode,
    ExamplesGrid,
    LicenseSplit,
}

struct DxCaseItem {
    slug: &'static str,
    icon_slug: &'static str,
    number: &'static str,
    track: DxTrack,
    category: &'static str,
    title: &'static str,
    lead: &'static str,
    command_label: &'static str,
    command: &'static str,
    steps: [(&'static str, &'static str); 4],
    links: &'static [(&'static str, &'static str)],
    visual: VisualStage,
}

const SDK_CLI_WALKTHROUGH: &str =
    "vmux new my_app --template desktop\ncd my_app && vmux serve\nvmux bundle --platform macos";

const RUST_EXAMPLE: &str = "use dioxus::prelude::*;\nuse vmux_sdk::prelude::*;\n\n#[component]\nfn HomePage() -> Element {\n    rsx! { main { h1 { \"Hello from Vmux SDK\" } } }\n}\n\nstatic HOME: Page = Page::pane(\"app://home/\", HomePage)\n    .titled(\"My App\");\n\nfn main() {\n    App::new()\n        .add_plugins(DefaultPlugins.set(WindowHostPlugin::new(\n            WindowHostConfig::new(\"My App\")\n                .size(960, 640)\n                .page(&HOME),\n        )))\n        .run();\n}";

const DX_VIDEO_ID: &str = "dx-ide-demo-video";
const DX_CHAPTER_STARTS: &[f64] = &[0.0, 5.0, 10.0, 15.0];

struct DxChapter {
    index: &'static str,
    time: &'static str,
    title_key: &'static str,
    detail_key: &'static str,
    start_sec: f64,
}

const DX_CHAPTERS: &[DxChapter] = &[
    DxChapter {
        index: "01",
        time: "0:00",
        title_key: "dx-ch1-title",
        detail_key: "dx-ch1-detail",
        start_sec: 0.0,
    },
    DxChapter {
        index: "02",
        time: "0:05",
        title_key: "dx-ch2-title",
        detail_key: "dx-ch2-detail",
        start_sec: 5.0,
    },
    DxChapter {
        index: "03",
        time: "0:10",
        title_key: "dx-ch3-title",
        detail_key: "dx-ch3-detail",
        start_sec: 10.0,
    },
    DxChapter {
        index: "04",
        time: "0:15",
        title_key: "dx-ch4-title",
        detail_key: "dx-ch4-detail",
        start_sec: 15.0,
    },
];

struct CuratedExample {
    target: &'static str,
    name: &'static str,
    summary_key: &'static str,
}

const CURATED_EXAMPLES: &[CuratedExample] = &[
    CuratedExample {
        target: "Desktop",
        name: "desktop_counter",
        summary_key: "dx-ex-desktop",
    },
    CuratedExample {
        target: "Web",
        name: "web",
        summary_key: "dx-ex-web",
    },
    CuratedExample {
        target: "TUI",
        name: "tui",
        summary_key: "dx-ex-tui",
    },
    CuratedExample {
        target: "Service",
        name: "service",
        summary_key: "dx-ex-service",
    },
];

const DX_CASES: &[DxCaseItem] = &[
    DxCaseItem {
        slug: "ide-workflow",
        icon_slug: "make-a-pr",
        number: "01",
        track: DxTrack::Ide,
        category: "Code with Vmux · End-to-End IDE",
        title: "Reproduce, edit, test, and open a PR in one window",
        lead: "Replace 5 disconnected tools—Browser, IDE, Terminal, Docker Desktop, and chat tabs—with one native Rust workspace where your agent sees the exact Chromium view, diffs, and test output.",
        command_label: "Install & bootstrap",
        command: "curl -fsSL https://vmux.ai/install | sh && vmux setup",
        steps: [
            (
                "Reproduce live in Chromium",
                "Open localhost previews and docs right beside your Session with shared page context.",
            ),
            (
                "Isolate on a clean worktree",
                "Branch safely and edit with native Rust LSP diagnostics, inline diffs, and Vim mode.",
            ),
            (
                "Run cargo test with explicit ACP approvals",
                "Execute commands in persistent local PTYs while approving agent tool calls explicitly.",
            ),
            (
                "Review diff and ship",
                "Inspect Git changes inline, save reusable Knowledge notes, and open the PR without leaving Vmux.",
            ),
        ],
        links: &[
            ("Getting started (DX)", "getting-started"),
            ("Code & Git", "code-and-git"),
            ("Agents", "agents"),
            ("Knowledge", "knowledge"),
        ],
        visual: VisualStage::ChapterVideo,
    },
    DxCaseItem {
        slug: "code-and-git",
        icon_slug: "code-and-git",
        number: "02",
        track: DxTrack::Ide,
        category: "Code with Vmux · Editor & Worktrees",
        title: "Edit with native LSP, inline Git diffs, and isolated worktrees",
        lead: "Stay fast on large Rust and TypeScript repos with syntax highlighting, live LSP diagnostics, side-by-side Git diff hunks, and persistent task branches.",
        command_label: "Bootstrap contributor environment",
        command: "vmux setup",
        steps: [
            (
                "Open project files with LSP",
                "Jump to symbols and inspect diagnostics without Electron overhead.",
            ),
            (
                "Compare working tree and branch diffs",
                "Review exact hunks inline before committing or pushing.",
            ),
            (
                "Keep parallel worktrees clean",
                "Switch tasks without stashing or clobbering active terminal sessions.",
            ),
            (
                "Pair with any ACP agent",
                "Use Claude, Codex, Gemini, or local agents with zero vendor lock-in.",
            ),
        ],
        links: &[
            ("Code & Git", "code-and-git"),
            ("Terminal", "terminal"),
            ("Projects & Sessions", "workspace"),
        ],
        visual: VisualStage::Screenshot {
            src: "/screenshots/code-and-git.png",
            alt: "Vmux Code Editor showing syntax-highlighted Rust code beside Git status",
            caption: "Native syntax highlighting, LSP diagnostics, and inline Git status inside one pane.",
        },
    },
    DxCaseItem {
        slug: "containers",
        icon_slug: "containers",
        number: "03",
        track: DxTrack::Ide,
        category: "Code with Vmux · Linux VM & Docker",
        title: "Run local Docker & Compose inside a built-in Apple Silicon VM",
        lead: "Boot an integrated Linux VM, manage Docker Compose stacks, stream container logs, and verify forwarded localhost endpoints right next to your code.",
        command_label: "Inspect local stack",
        command: "docker compose up -d && docker compose logs -f",
        steps: [
            (
                "Start the native Linux VM",
                "Run containers directly on Apple Silicon with automatic localhost port forwarding.",
            ),
            (
                "Monitor Compose groups and logs",
                "Watch container health and stdout alongside your editor and browser.",
            ),
            (
                "Test endpoints in Browser",
                "Hit forwarded localhost routes without switching windows.",
            ),
            (
                "Debug failures with an agent",
                "Share live logs and failing HTTP responses directly inside a Session.",
            ),
        ],
        links: &[
            ("VM & Docker", "containers"),
            ("Terminal", "terminal"),
            ("Remote access", "remote"),
        ],
        visual: VisualStage::Screenshot {
            src: "/screenshots/containers-vm.png",
            alt: "Vmux Apple Silicon Linux VM and Docker container workspace",
            caption: "Built-in Apple Silicon Linux VM, Compose management, and automatic localhost forwarding.",
        },
    },
    DxCaseItem {
        slug: "sdk-cli",
        icon_slug: "framework",
        number: "04",
        track: DxTrack::Sdk,
        category: "Build with Vmux SDK · MIT / Apache-2.0",
        title: "Scaffold, hot-reload, and bundle cross-platform Rust apps",
        lead: "Build standalone Desktop, Web, TUI, Mobile, and Service applications on one Bevy ECS + Dioxus architecture with a single CLI workflow.",
        command_label: "3-command workflow",
        command: SDK_CLI_WALKTHROUGH,
        steps: [
            (
                "Scaffold with vmux new",
                "Generate a typed desktop, web, TUI, mobile, or service project in seconds.",
            ),
            (
                "Develop with vmux serve",
                "Auto-compile Tailwind CSS and hot-reload Dioxus pages backed by Bevy ECS.",
            ),
            (
                "Compose typed UiState & UiEvent",
                "Keep domain state in ECS entities with one-way snapshots and explicit intent events.",
            ),
            (
                "Ship with vmux bundle",
                "Package signed macOS, Linux, Web, or mobile artifacts from the same codebase.",
            ),
        ],
        links: &[
            ("Framework quickstart", "framework-quickstart"),
            ("Core concepts", "framework-core-concepts"),
            ("Windows & pages", "framework-windows-and-pages"),
        ],
        visual: VisualStage::SdkCode,
    },
    DxCaseItem {
        slug: "sdk-examples",
        icon_slug: "terminal",
        number: "05",
        track: DxTrack::Sdk,
        category: "Build with Vmux SDK · Runnable Examples",
        title: "Explore Desktop, Web, TUI, and Service examples in one command",
        lead: "Skip boilerplate and run focused, working examples across every supported target before adapting them to your own workspace.",
        command_label: "List all runnable examples",
        command: "vmux example --list",
        steps: [
            (
                "Desktop native window",
                "Run desktop_counter to see WindowHostPlugin, Dioxus pages, and typed IPC.",
            ),
            (
                "SSR & hydrated Web",
                "Run web to serve Dioxus SSR pages directly from a Bevy ECS world.",
            ),
            (
                "Zero-flicker TUI",
                "Run tui to render interactive terminal views on vmux_tui_dom.",
            ),
            (
                "Headless Service daemon",
                "Run service to host Tokio/HTTP endpoints on the exact same ECS primitives.",
            ),
        ],
        links: &[
            ("Examples catalog", "framework-examples"),
            ("Testing & plugins", "framework-testing-and-plugins"),
            ("Framework overview", "framework"),
        ],
        visual: VisualStage::ExamplesGrid,
    },
    DxCaseItem {
        slug: "sdk-licensing",
        icon_slug: "knowledge",
        number: "06",
        track: DxTrack::Sdk,
        category: "Build with Vmux SDK · Licensing & Crates",
        title: "Adopt MIT / Apache-2.0 SDK crates with clear license boundaries",
        lead: "Every framework crate under crates/sdk/ is permissively dual-licensed MIT OR Apache-2.0 with zero GPL dependencies, cleanly separated from the GPL-3.0 Vmux product.",
        command_label: "Add the SDK meta-crate",
        command: "cargo add vmux_sdk",
        steps: [
            (
                "Permissive SDK layer",
                "Build commercial or open-source Rust apps on crates/sdk/* with no copyleft obligations.",
            ),
            (
                "Enforced dependency DAG",
                "CI verifies every SDK crate stays free of GPL product dependencies and metadata issues.",
            ),
            (
                "Modular feature flags",
                "Enable only the primitives you need: ECS, UI, HTTP/QUIC, Git, LSP, capture, or TUI.",
            ),
            (
                "Open-source product harness",
                "Inspect or fork the GPL-3.0 Vmux desktop, CLI, and mobile apps as full references.",
            ),
        ],
        links: &[
            ("Crates & macros reference", "framework-reference"),
            ("Architecture", "architecture"),
        ],
        visual: VisualStage::LicenseSplit,
    },
];

#[component]
pub fn Framework() -> Element {
    let mut filter = use_signal(|| Option::<DxTrack>::None);
    let selected = filter();
    let visible: Vec<&'static DxCaseItem> = DX_CASES
        .iter()
        .filter(|item| selected.is_none_or(|track| item.track == track))
        .collect();

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"dx-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"dx-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"dx-subtitle\")}"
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
                                "{t(\"uc-all\")} ({DX_CASES.len()})"
                            }
                            for track in DxTrack::ALL {
                                button {
                                    r#type: "button",
                                    class: if selected == Some(*track) {
                                        "cursor-pointer rounded-full border border-primary/50 bg-primary/15 px-3.5 py-1.5 text-xs font-medium text-text sm:text-sm"
                                    } else {
                                        "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text sm:text-sm"
                                    },
                                    onclick: move |_| filter.set(Some(*track)),
                                    "{t(track.label())}"
                                }
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Developer tracks",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            for track in DxTrack::ALL {
                                div { class: "mb-6 last:mb-0",
                                    button {
                                        r#type: "button",
                                        class: if selected == Some(*track) {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between text-left font-mono text-[11px] uppercase tracking-[0.14em] text-link"
                                        } else {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between text-left font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint hover:text-text"
                                        },
                                        onclick: move |_| {
                                            if filter() == Some(*track) {
                                                filter.set(None);
                                            } else {
                                                filter.set(Some(*track));
                                            }
                                        },
                                        "{t(track.label())}"
                                    }
                                    ul { class: "space-y-0.5",
                                        for item in DX_CASES.iter().filter(|entry| entry.track == *track) {
                                            li {
                                                a {
                                                    class: "group flex items-center gap-2 rounded-md border-l-2 border-transparent py-1.5 pl-2.5 pr-2 text-sm text-text-muted no-underline hover:border-border-strong hover:bg-surface/70 hover:text-text",
                                                    href: "#{item.slug}",
                                                    onclick: move |_| {
                                                        if filter().is_some_and(|active| active != item.track) {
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
                            DxCaseSection {
                                slug: item.slug.to_string(),
                                number: item.number.to_string(),
                                category: item.category.to_string(),
                                title: item.title.to_string(),
                                lead: item.lead.to_string(),
                                command_label: item.command_label.to_string(),
                                command: item.command.to_string(),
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
                                visual: item.visual,
                            }
                        }
                    }
                }
                DxClosingCta {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn DxCaseSection(
    slug: String,
    number: String,
    category: String,
    title: String,
    lead: String,
    command_label: String,
    command: String,
    steps: Vec<(String, String)>,
    links: Vec<(String, String)>,
    visual: VisualStage,
) -> Element {
    rsx! {
        section { id: "{slug}", class: "scroll-mt-24 py-14 sm:py-16",
            div { class: "grid gap-10 xl:grid-cols-[0.95fr_1.05fr] xl:items-start xl:gap-12",
                div {
                    p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                        "{number} — {category}"
                    }
                    h2 { class: "mt-3 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{title}"
                    }
                    p { class: "mt-3 text-base leading-relaxed text-text-muted",
                        "{lead}"
                    }
                    div { class: "mt-5 overflow-hidden rounded-xl border border-border bg-code-bg",
                        div { class: "flex items-center justify-between border-b border-border px-4 py-2 font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                            span { "{command_label}" }
                            CopyButton {
                                text: command.clone(),
                                toast_message: "Command copied".to_string(),
                            }
                        }
                        pre { class: "overflow-x-auto p-4 font-mono text-xs leading-relaxed text-text sm:text-sm",
                            code { "{command}" }
                        }
                    }
                    ol { class: "mt-5 divide-y divide-border border-y border-border",
                        for (idx, (head, detail)) in steps.into_iter().enumerate() {
                            li { class: "flex items-baseline gap-4 py-3",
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
                    div { class: "mt-5 flex flex-wrap gap-x-5 gap-y-2 text-sm",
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
                match visual {
                    VisualStage::ChapterVideo => rsx! { DxDemoPlayer {} },
                    VisualStage::Screenshot { src, alt, caption } => rsx! {
                        figure { class: "overflow-hidden rounded-xl border border-border bg-surface",
                            img {
                                src: "{src}",
                                alt: "{alt}",
                                loading: "lazy",
                                class: "block h-auto w-full border-b border-border bg-bg",
                            }
                            figcaption { class: "px-4 py-3 text-xs leading-relaxed text-text-muted",
                                "{caption}"
                            }
                        }
                    },
                    VisualStage::SdkCode => rsx! { SdkCodeStage {} },
                    VisualStage::ExamplesGrid => rsx! { ExamplesStage {} },
                    VisualStage::LicenseSplit => rsx! { LicenseStage {} },
                }
            }
        }
    }
}

#[component]
fn DxDemoPlayer() -> Element {
    let mut active_step = use_signal(|| 0usize);
    let mut step_progress = use_signal(|| 0.0f64);
    use_video_chapters(DX_VIDEO_ID, DX_CHAPTER_STARTS, active_step, step_progress);
    let current = active_step();
    let progress_pct = (step_progress() * 100.0).clamp(0.0, 100.0);

    rsx! {
        figure { class: "overflow-hidden rounded-xl border border-border-strong bg-surface",
            video {
                id: DX_VIDEO_ID,
                class: "block h-auto w-full bg-black",
                src: "/vmux-demo.mp4",
                poster: "/vmux-demo.jpg",
                controls: true,
                autoplay: true,
                muted: true,
                r#loop: true,
                playsinline: true,
                preload: "metadata",
                aria_label: "Vmux IDE workflow demo showing Browser, worktree editor, terminal cargo test, and Git diff",
            }
            div { class: "grid divide-y divide-border border-t border-border sm:grid-cols-2 sm:divide-x",
                for (idx, chapter) in DX_CHAPTERS.iter().enumerate() {
                    button {
                        r#type: "button",
                        aria_pressed: if idx == current { "true" } else { "false" },
                        class: if idx == current {
                            "relative flex cursor-pointer flex-col gap-1 bg-white/[0.045] px-4 py-3 text-left transition-colors duration-150"
                        } else {
                            "relative flex cursor-pointer flex-col gap-1 px-4 py-3 text-left transition-colors duration-150 hover:bg-white/[0.025]"
                        },
                        onclick: move |_| {
                            active_step.set(idx);
                            step_progress.set(0.0);
                            seek_video(DX_VIDEO_ID, chapter.start_sec);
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
                        p { class: if idx == current { "text-xs font-medium text-text" } else { "text-xs font-medium text-text-muted" },
                            "{t(chapter.title_key)}"
                        }
                        p { class: "text-[11px] leading-relaxed text-text-muted",
                            "{t(chapter.detail_key)}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SdkCodeStage() -> Element {
    let rust_html = markdown::highlight_code("rust", RUST_EXAMPLE);
    rsx! {
        div { class: "overflow-hidden rounded-xl border border-border bg-code-bg",
            div { class: "flex items-center justify-between border-b border-border bg-surface/60 px-4 py-2.5 font-mono text-xs text-text-faint",
                span { "src/main.rs · vmux_sdk (MIT OR Apache-2.0)" }
                CopyButton {
                    text: RUST_EXAMPLE.to_string(),
                    toast_message: "Rust example copied".to_string(),
                }
            }
            pre { class: "overflow-x-auto p-4",
                code {
                    class: "font-mono text-xs leading-relaxed sm:text-sm",
                    dangerous_inner_html: "{rust_html}",
                }
            }
            div { class: "border-t border-border bg-surface/40 px-4 py-3 text-xs leading-relaxed text-text-muted",
                "{t(\"dx-sdk-cli-note\")}"
            }
        }
    }
}

#[component]
fn ExamplesStage() -> Element {
    rsx! {
        div { class: "grid gap-4 sm:grid-cols-2",
            for example in CURATED_EXAMPLES {
                ExampleCard {
                    target: example.target.to_string(),
                    name: example.name.to_string(),
                    summary: t(example.summary_key).to_string(),
                }
            }
        }
    }
}

#[component]
fn ExampleCard(target: String, name: String, summary: String) -> Element {
    let command = format!("vmux example {name}");
    rsx! {
        div { class: "flex flex-col justify-between gap-3 rounded-xl border border-border bg-surface/50 p-4",
            div {
                span { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                    "{target}"
                }
                p { class: "mt-1 font-mono text-sm font-semibold text-text", "{name}" }
                p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{summary}" }
            }
            div { class: "flex items-center justify-between gap-2 rounded-lg border border-border bg-code-bg px-2.5 py-1.5 font-mono text-[11px] text-text-muted",
                code { class: "truncate text-text", "{command}" }
                CopyButton {
                    text: command,
                    toast_message: format!("Copied vmux example {name}"),
                }
            }
        }
    }
}

#[component]
fn LicenseStage() -> Element {
    rsx! {
        div { class: "overflow-hidden rounded-xl border border-border bg-surface/40",
            div { class: "border-b border-border bg-surface px-4 py-3",
                p { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                    "{t(\"dx-license-kicker\")}"
                }
            }
            div { class: "divide-y divide-border",
                div { class: "p-5",
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "font-mono text-xs font-semibold text-text", "crates/sdk/*" }
                        span { class: "rounded-full border border-border-strong bg-surface px-2.5 py-0.5 font-mono text-[11px] text-text",
                            "MIT OR Apache-2.0"
                        }
                    }
                    p { class: "mt-2 text-xs leading-relaxed text-text-muted sm:text-sm",
                        "{t(\"dx-license-sdk\")}"
                    }
                }
                div { class: "p-5",
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "font-mono text-xs font-semibold text-text", "Vmux App & Features" }
                        span { class: "rounded-full border border-border bg-surface/60 px-2.5 py-0.5 font-mono text-[11px] text-text-muted",
                            "GPL-3.0-or-later"
                        }
                    }
                    p { class: "mt-2 text-xs leading-relaxed text-text-muted sm:text-sm",
                        "{t(\"dx-license-product\")}"
                    }
                }
            }
        }
    }
}

#[component]
fn DxClosingCta() -> Element {
    rsx! {
        section { class: "border-t border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-6 px-6 py-16 sm:flex-row sm:items-center sm:justify-between sm:py-20",
                div { class: "max-w-xl",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"dx-track-ide-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"dx-track-ide-title\")}"
                    }
                }
                div { class: "flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    InstallCommand {}
                    a {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                        href: GITHUB_URL,
                        target: "_blank",
                        rel: "noopener noreferrer",
                        "{t(\"nav-github\")} →"
                    }
                }
            }
        }
    }
}
