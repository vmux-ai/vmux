use dioxus::prelude::*;

use crate::demos;
use crate::i18n::t;
use crate::lightbox::ExpandableImage;
use crate::mdx::render::InlineText;
use crate::site::{
    CopyButton, FRAMEWORK_DOCS_URL, GITHUB_URL, TryInVmuxButton, run_prompt_deep_link,
};

use super::TargetIcon;

#[derive(PartialEq)]
struct CuratedExample {
    target: &'static str,
    name: &'static str,
    summary_key: &'static str,
    screenshot: &'static str,
    alt: &'static str,
}

const CURATED_EXAMPLES: &[CuratedExample] = &[
    CuratedExample {
        target: "Desktop",
        name: "desktop_counter",
        summary_key: "dx-ex-desktop",
        screenshot: "/screenshots/feature-ui-gallery.png",
        alt: "Native macOS Desktop declarative Dioxus UI built with Bevy ECS and Vmux SDK",
    },
    CuratedExample {
        target: "Web",
        name: "web",
        summary_key: "dx-ex-web",
        screenshot: "/screenshots/browser-shared.png",
        alt: "SSR and hydrated Web target rendered in Chromium",
    },
    CuratedExample {
        target: "TUI",
        name: "tui",
        summary_key: "dx-ex-tui",
        screenshot: "/screenshots/layout-panes.png",
        alt: "Multi-pane layout and zero-flicker terminal UI powered by FlexPlugin and vmux_tui_dom",
    },
    CuratedExample {
        target: "Mobile",
        name: "mobile",
        summary_key: "dx-ex-mobile",
        screenshot: "/screenshots/feature-simulator.png",
        alt: "iOS client sharing the exact same ECS UiState and UiEvent contracts inside Vmux Simulator",
    },
    CuratedExample {
        target: "Service",
        name: "service",
        summary_key: "dx-ex-service",
        screenshot: "/screenshots/containers-vm.png",
        alt: "Headless Tokio and HTTP service daemon running beside live containers",
    },
];

#[component]
pub fn ArchitectureDiagram() -> Element {
    rsx! {
        svg {
            class: "block h-auto w-full min-w-[520px]",
            view_box: "0 0 800 248",
            fill: "none",
            role: "img",
            "aria-label": "Vmux Framework architecture: Bevy ECS exchanges UiState and UiEvent with Dioxus UI, delegates IO to stateless Drivers, and runs headlessly for CLI, Daemons, and Tests",
            defs {
                marker {
                    id: "fw-arrow",
                    view_box: "0 0 10 10",
                    ref_x: "8",
                    ref_y: "5",
                    marker_width: "6",
                    marker_height: "6",
                    orient: "auto-start-reverse",
                    path { d: "M 0 1 L 10 5 L 0 9 z", fill: "currentColor" }
                }
            }
            rect { x: "24", y: "24", width: "260", height: "92", rx: "16", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "154", y: "64", text_anchor: "middle", fill: "var(--foreground)", font_size: "17", font_weight: "600", "Bevy ECS" }
            text { x: "154", y: "90", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12.5", "App State & Systems" }
            rect { x: "516", y: "24", width: "260", height: "92", rx: "16", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "646", y: "64", text_anchor: "middle", fill: "var(--foreground)", font_size: "17", font_weight: "600", "Dioxus UI" }
            text { x: "646", y: "90", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12.5", "Desktop · Web · TUI · Mobile" }
            rect { x: "24", y: "162", width: "260", height: "68", rx: "14", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "154", y: "192", text_anchor: "middle", fill: "var(--foreground)", font_size: "14.5", font_weight: "600", "IO Drivers" }
            text { x: "154", y: "214", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12", "Files · Network · OS" }
            rect { x: "516", y: "162", width: "260", height: "68", rx: "14", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "646", y: "192", text_anchor: "middle", fill: "var(--foreground)", font_size: "14.5", font_weight: "600", "Headless" }
            text { x: "646", y: "214", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12", "CLI · Daemon · Tests" }
            g { class: "text-text-muted",
                line { x1: "288", y1: "54", x2: "508", y2: "54", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#fw-arrow)" }
                line { x1: "508", y1: "88", x2: "288", y2: "88", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#fw-arrow)" }
                line { x1: "130", y1: "118", x2: "130", y2: "156", stroke: "currentColor", stroke_width: "1.5", marker_end: "url(#fw-arrow)" }
                line { x1: "178", y1: "156", x2: "178", y2: "118", stroke: "currentColor", stroke_width: "1.5", marker_end: "url(#fw-arrow)" }
                line { x1: "288", y1: "196", x2: "512", y2: "196", stroke: "currentColor", stroke_width: "1.4", stroke_dasharray: "5 4" }
            }
            rect { x: "352", y: "40", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "57", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiState" }
            rect { x: "352", y: "75", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "92", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiEvent" }
        }
    }
}

#[component]
pub fn HostDiagram() -> Element {
    rsx! {
        svg {
            class: "block h-auto w-full min-w-[520px]",
            view_box: "0 0 800 256",
            fill: "none",
            role: "img",
            "aria-label": "Portable ECS Host runs locally or in the cloud and serves Desktop, Mobile, TUI, Web, and CLI clients over typed UiState and UiEvent transport",
            defs {
                marker {
                    id: "host-arrow",
                    view_box: "0 0 10 10",
                    ref_x: "8",
                    ref_y: "5",
                    marker_width: "6",
                    marker_height: "6",
                    orient: "auto-start-reverse",
                    path { d: "M 0 1 L 10 5 L 0 9 z", fill: "currentColor" }
                }
            }
            rect { x: "24", y: "24", width: "260", height: "208", rx: "18", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "154", y: "60", text_anchor: "middle", fill: "var(--foreground)", font_size: "16.5", font_weight: "600", "Portable ECS Host" }
            text { x: "154", y: "82", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12", "Same Rust app logic anywhere" }
            rect { x: "48", y: "102", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "154", y: "123", text_anchor: "middle", fill: "var(--foreground)", font_size: "13", font_weight: "600", "Local" }
            text { x: "154", y: "139", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Embedded Desktop · Daemon" }
            rect { x: "48", y: "162", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "154", y: "183", text_anchor: "middle", fill: "var(--foreground)", font_size: "13", font_weight: "600", "Cloud" }
            text { x: "154", y: "199", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Remote Linux Server · Container" }

            rect { x: "516", y: "24", width: "260", height: "208", rx: "18", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "646", y: "60", text_anchor: "middle", fill: "var(--foreground)", font_size: "16.5", font_weight: "600", "Thin Clients" }
            text { x: "646", y: "82", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12", "Render state & send intent" }
            rect { x: "540", y: "100", width: "100", height: "34", rx: "9", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "590", y: "121", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "500", "Desktop" }
            rect { x: "652", y: "100", width: "100", height: "34", rx: "9", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "702", y: "121", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "500", "Mobile" }
            rect { x: "540", y: "144", width: "100", height: "34", rx: "9", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "590", y: "165", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "500", "TUI" }
            rect { x: "652", y: "144", width: "100", height: "34", rx: "9", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "702", y: "165", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "500", "Web" }
            rect { x: "540", y: "188", width: "212", height: "30", rx: "9", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "646", y: "207", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_weight: "500", "CLI · Agents (MCP)" }

            g { class: "text-text-muted",
                line { x1: "288", y1: "104", x2: "508", y2: "104", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#host-arrow)" }
                line { x1: "508", y1: "146", x2: "288", y2: "146", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#host-arrow)" }
            }
            rect { x: "352", y: "90", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "107", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiState" }
            rect { x: "352", y: "133", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "150", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiEvent" }
            text { x: "400", y: "184", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", font_family: "ui-monospace, SFMono-Regular, monospace", "IPC · QUIC · WS" }
        }
    }
}

struct WorkflowStepSpec {
    head_key: &'static str,
    detail_key: &'static str,
    badge: &'static str,
    command: &'static str,
    demo_slug: Option<&'static str>,
    screenshot: &'static str,
    alt: &'static str,
}

const WORKFLOW_STEPS: &[WorkflowStepSpec] = &[
    WorkflowStepSpec {
        head_key: "fw-wf-s1-head",
        detail_key: "fw-wf-s1-detail",
        badge: "Step 01",
        command: "vmux new my_app && cd my_app",
        demo_slug: None,
        screenshot: "/screenshots/code-and-git.png",
        alt: "Scaffolding a Vmux Rust plugin and Dioxus view in the code editor",
    },
    WorkflowStepSpec {
        head_key: "fw-wf-s2-head",
        detail_key: "fw-wf-s2-detail",
        badge: "Step 02",
        command: "vmux serve",
        demo_slug: None,
        screenshot: "/screenshots/feature-inspector.png",
        alt: "Running locally with hot reload and inspecting live ECS state at vmux://debug/",
    },
    WorkflowStepSpec {
        head_key: "fw-wf-s3-head",
        detail_key: "fw-wf-s3-detail",
        badge: "Step 03",
        command: "vmux run",
        demo_slug: Some("extend-vmux"),
        screenshot: "/screenshots/feature-workflows.png",
        alt: "Using a custom page, slash workflow, and MCP tool live inside Vmux",
    },
    WorkflowStepSpec {
        head_key: "fw-wf-s4-head",
        detail_key: "fw-wf-s4-detail",
        badge: "Step 04",
        command: "cargo test && vmux build -p release",
        demo_slug: None,
        screenshot: "/screenshots/feature-simulator.png",
        alt: "Running headless ECS tests and building release artifacts for Desktop, Web, and Mobile",
    },
];

#[component]
pub fn ExtendWorkflowSteps() -> Element {
    let mut active_step = use_signal(|| 0usize);
    let current = active_step().min(WORKFLOW_STEPS.len().saturating_sub(1));
    let step = &WORKFLOW_STEPS[current];
    let catalog = demos::catalog();
    let media_base = catalog.effective_media_base_url();

    rsx! {
        div { class: "mt-6 grid gap-6 lg:grid-cols-[minmax(0,1fr)_19rem] lg:items-start",
            div { class: "space-y-3",
                div { class: "media-stage media-stage-framework",
                    div { class: "media-window",
                        if let Some(slug) = step.demo_slug
                            && let Some(entry) = catalog.find(slug)
                        {
                            {
                                let video_id = format!("fw-wf-video-{}", current + 1);
                                let click_id = video_id.clone();
                                let src = entry.video_url(media_base);
                                let poster = entry.poster_url(media_base);
                                rsx! {
                                    video {
                                        key: "{video_id}",
                                        id: "{video_id}",
                                        class: "animate-panel-reveal block h-auto w-full cursor-pointer",
                                        src: "{src}",
                                        poster: "{poster}",
                                        autoplay: true,
                                        muted: true,
                                        r#loop: true,
                                        playsinline: true,
                                        preload: "metadata",
                                        aria_label: "{step.alt}",
                                        onclick: move |_| crate::video_hooks::toggle_play(&click_id),
                                    }
                                }
                            }
                        } else {
                            ExpandableImage {
                                key: "{step.screenshot}",
                                src: step.screenshot.to_string(),
                                alt: step.alt.to_string(),
                                class: "animate-panel-reveal block h-auto w-full".to_string(),
                            }
                        }
                    }
                }
                div { class: "code-surface group group/try relative flex items-center gap-2 rounded-xl border px-4 py-2.5",
                    span { class: "select-none font-mono text-xs text-white/40", "$" }
                    code { class: "min-w-0 flex-1 truncate font-mono text-xs text-[#f0f3f7] sm:text-sm",
                        "{step.command}"
                    }
                    div { class: "pointer-events-none absolute right-2 top-1/2 flex -translate-y-1/2 items-center gap-1.5 rounded-md bg-[#14161a]/95 pl-2 opacity-0 backdrop-blur-sm transition-opacity duration-150 group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100",
                        CopyButton {
                            text: step.command.to_string(),
                            toast_message: t("toast-command-copied").to_string(),
                            dark_surface: true,
                        }
                        TryInVmuxButton { url: run_prompt_deep_link(step.command) }
                    }
                }
            }

            ol { class: "m-0 flex list-none flex-col border-l border-border",
                for (idx, item) in WORKFLOW_STEPS.iter().enumerate() {
                    li {
                        button {
                            r#type: "button",
                            aria_pressed: if idx == current { "true" } else { "false" },
                            class: "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40",
                            onclick: move |_| active_step.set(idx),
                            if idx == current {
                                span {
                                    aria_hidden: "true",
                                    class: "pointer-events-none absolute -left-[2px] top-0 h-full w-[2px] bg-text",
                                }
                            }
                            span { class: if idx == current { "shrink-0 font-mono text-[11px] text-text" } else { "shrink-0 font-mono text-[11px] text-text-faint" },
                                "0{idx + 1}"
                            }
                            div { class: "min-w-0 flex-1",
                                div { class: "flex items-baseline justify-between gap-2",
                                    p { class: if idx == current { "text-sm font-medium text-text" } else { "text-sm font-medium text-text-muted" },
                                        "{t(item.head_key)}"
                                    }
                                    span { class: "shrink-0 font-mono text-[10px] text-text-faint",
                                        "{item.badge}"
                                    }
                                }
                                div {
                                    class: if idx == current {
                                        "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                    } else {
                                        "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                    },
                                    div { class: "overflow-hidden",
                                        p { class: "pt-1 text-xs leading-relaxed text-text-muted",
                                            InlineText { text: t(item.detail_key).to_string() }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ExamplesGrid() -> Element {
    rsx! {
        div { class: "mt-6 grid gap-4 sm:grid-cols-2",
            for example in CURATED_EXAMPLES {
                ExampleCard { example }
            }
        }
    }
}

#[component]
fn ExampleCard(example: &'static CuratedExample) -> Element {
    let command = format!("vmux example {}", example.name);
    rsx! {
        div { class: "flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
            ExpandableImage {
                src: example.screenshot.to_string(),
                alt: example.alt.to_string(),
                class: "block aspect-[16/10] w-full border-b border-border bg-bg object-cover".to_string(),
            }
            div { class: "flex flex-1 flex-col justify-between gap-3 p-4",
                div {
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "font-mono text-xs font-medium text-text", "{example.name}" }
                        TargetIcon { target: example.target }
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-text-muted", "{t(example.summary_key)}" }
                }
                div { class: "code-surface group group/try relative flex items-center gap-2 rounded-lg border px-3 py-2",
                    span { class: "select-none font-mono text-[11px] text-white/40", "$" }
                    code { class: "min-w-0 flex-1 truncate font-mono text-[11px] text-[#f0f3f7]",
                        "{command}"
                    }
                    div { class: "pointer-events-none absolute right-1.5 top-1/2 flex -translate-y-1/2 items-center gap-1.5 rounded-md bg-[#14161a]/95 pl-2 opacity-0 backdrop-blur-sm transition-opacity duration-150 group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100",
                        CopyButton {
                            text: command.clone(),
                            toast_message: t("toast-command-copied").to_string(),
                            dark_surface: true,
                        }
                        TryInVmuxButton { url: run_prompt_deep_link(&command) }
                    }
                }
            }
        }
    }
}

#[component]
pub fn DebugCards() -> Element {
    rsx! {
        div { class: "mt-6 grid gap-4 sm:grid-cols-2",
            div { class: "group/try flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
                ExpandableImage {
                    src: "/screenshots/feature-inspector.png".to_string(),
                    alt: "Live Bevy ECS Inspector showing entities, snapshots, and diffs at vmux://debug/".to_string(),
                    class: "block aspect-[16/10] w-full border-b border-border bg-bg object-cover".to_string(),
                }
                div { class: "flex flex-1 flex-col justify-between gap-3 p-4",
                    div {
                        p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-test-debug-title\")}" }
                        p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-test-debug-body\")}" }
                    }
                    div { class: "flex items-center justify-between gap-2",
                        code { class: "font-mono text-[11px] text-text-faint", "vmux://debug/" }
                        TryInVmuxButton { url: "vmux://debug/".to_string() }
                    }
                }
            }
            div { class: "group/try flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
                ExpandableImage {
                    src: "/screenshots/feature-ui-gallery.png".to_string(),
                    alt: "Interactive UI Component Gallery at vmux://ui/ across Light, Dark, and all 6 themes".to_string(),
                    class: "block aspect-[16/10] w-full border-b border-border bg-bg object-cover".to_string(),
                }
                div { class: "flex flex-1 flex-col justify-between gap-3 p-4",
                    div {
                        p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-test-gallery-title\")}" }
                        p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-test-gallery-body\")}" }
                    }
                    div { class: "flex items-center justify-between gap-2",
                        code { class: "font-mono text-[11px] text-text-faint", "vmux://ui/" }
                        TryInVmuxButton { url: "vmux://ui/".to_string() }
                    }
                }
            }
        }
    }
}

#[component]
pub fn LicenseCards() -> Element {
    rsx! {
        div { class: "mt-4 grid gap-4 sm:grid-cols-2",
            div { class: "rounded-xl border border-border bg-surface/60 p-5",
                p { class: "font-mono text-xs uppercase tracking-[0.12em] text-text",
                    "MIT OR Apache-2.0 · Framework SDK"
                }
                p { class: "mt-2 text-sm leading-relaxed text-text-muted",
                    "{t(\"dx-license-sdk\")}"
                }
            }
            div { class: "rounded-xl border border-border bg-surface/60 p-5",
                p { class: "font-mono text-xs uppercase tracking-[0.12em] text-text",
                    "GPL-3.0-or-later · Vmux Desktop App"
                }
                p { class: "mt-2 text-sm leading-relaxed text-text-muted",
                    "{t(\"dx-license-product\")}"
                }
            }
        }
    }
}

#[component]
pub fn FooterLinks() -> Element {
    rsx! {
        div { class: "mt-6 flex flex-wrap items-center gap-x-5 gap-y-2 text-sm",
            a {
                class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover",
                href: FRAMEWORK_DOCS_URL,
                target: "_blank",
                rel: "noopener noreferrer",
                "{t(\"footer-sdk-reference\")} ↗"
            }
            a {
                class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover",
                href: GITHUB_URL,
                target: "_blank",
                rel: "noopener noreferrer",
                "{t(\"nav-github\")} ↗"
            }
        }
    }
}
