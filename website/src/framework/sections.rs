use dioxus::prelude::*;

use crate::i18n::t;
use crate::site::{
    CopyButton, FRAMEWORK_DOCS_URL, GITHUB_URL, TryInVmuxButton, run_prompt_deep_link,
};

use super::snippets::{
    CLI_DEV_LOOP, CURATED_EXAMPLES, CuratedExample, FEATURE_PLUGIN_CODE, FEATURE_RON_CODE,
    HEADLESS_TEST_CODE, IPC_CONTRACT_CODE, PRIMITIVE_ROWS, PURE_DATA_ECS_CODE, SDK_CRATES,
};
use super::{CodeBlock, TargetIcon, TutorialFigure};

#[component]
pub fn ArchitectureSection() -> Element {
    rsx! {
        section { id: "architecture", "data-framework": "architecture", class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{t(\"fw-arch-title\")}"
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"fw-arch-body\")}"
                    }
                }
                TryInVmuxButton { url: "vmux://debug/".to_string() }
            }

            div { class: "mt-6 overflow-x-auto rounded-2xl border border-border bg-surface/60 p-4 sm:p-6",
                ArchitectureDiagram {}
            }

            div { class: "mt-6 grid gap-4 sm:grid-cols-2",
                for idx in 1..=4 {
                    div { class: "rounded-xl border border-border bg-surface/50 p-4",
                        p { class: "text-sm font-medium text-text",
                            {t(&format!("fw-arch-why-{idx}-title"))}
                        }
                        p { class: "mt-1.5 text-xs leading-relaxed text-text-muted",
                            {t(&format!("fw-arch-why-{idx}-body"))}
                        }
                    }
                }
            }

            div { class: "mt-7",
                p { class: "font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                    "{t(\"fw-arch-primitives-title\")}"
                }
                div { class: "mt-3 overflow-x-auto rounded-xl border border-border",
                    table { class: "w-full border-collapse text-left text-xs sm:text-sm",
                        thead { class: "border-b border-border bg-surface/70 font-mono text-[11px] uppercase tracking-[0.08em] text-text-faint",
                            tr {
                                th { class: "px-4 py-2.5 font-medium", "{t(\"fw-arch-col-primitive\")}" }
                                th { class: "px-4 py-2.5 font-medium", "{t(\"fw-arch-col-role\")}" }
                                th { class: "px-4 py-2.5 font-medium", "{t(\"fw-arch-col-react\")}" }
                            }
                        }
                        tbody { class: "divide-y divide-border",
                            for row in PRIMITIVE_ROWS {
                                tr { class: "bg-bg/40",
                                    td { class: "whitespace-nowrap px-4 py-2.5 font-mono text-xs font-medium text-text",
                                        "{row.primitive}"
                                    }
                                    td { class: "px-4 py-2.5 text-xs leading-relaxed text-text-muted",
                                        "{row.role}"
                                    }
                                    td { class: "whitespace-nowrap px-4 py-2.5 font-mono text-[11px] text-text-faint",
                                        "{row.react_equiv}"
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
fn ArchitectureDiagram() -> Element {
    rsx! {
        svg {
            class: "block h-auto w-full min-w-[600px]",
            view_box: "0 0 880 300",
            fill: "none",
            role: "img",
            "aria-label": "Vmux Framework end-to-end architecture: Bevy ECS Host connected to Declarative Dioxus UI via typed UiState and UiEvent bridge, plus stateless IO drivers",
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

            rect {
                x: "16",
                y: "20",
                width: "250",
                height: "152",
                rx: "14",
                fill: "var(--card)",
                stroke: "var(--border)",
                stroke_width: "1.5",
            }
            text {
                x: "34",
                y: "46",
                fill: "var(--muted-foreground)",
                font_size: "10",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                letter_spacing: "1.2",
                "CANONICAL HOST"
            }
            text {
                x: "34",
                y: "70",
                fill: "var(--foreground)",
                font_size: "15",
                font_weight: "600",
                "App (Bevy ECS Host)"
            }
            text {
                x: "34",
                y: "96",
                fill: "var(--muted-foreground)",
                font_size: "11.5",
                "Pure-Data Entities & Components"
            }
            text {
                x: "34",
                y: "116",
                fill: "var(--muted-foreground)",
                font_size: "11.5",
                "Private Systems & Observers"
            }
            text {
                x: "34",
                y: "136",
                fill: "var(--muted-foreground)",
                font_size: "11.5",
                "Phased SystemSets & feature.ron"
            }
            text {
                x: "34",
                y: "156",
                fill: "var(--muted-foreground)",
                font_size: "11",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                "vmux://debug/ live inspector"
            }

            rect {
                x: "316",
                y: "34",
                width: "248",
                height: "124",
                rx: "14",
                fill: "var(--muted)",
                stroke: "var(--input)",
                stroke_width: "1.5",
            }
            text {
                x: "334",
                y: "60",
                fill: "var(--muted-foreground)",
                font_size: "10",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                letter_spacing: "1.2",
                "TYPED IPC BRIDGE"
            }
            text {
                x: "334",
                y: "84",
                fill: "var(--foreground)",
                font_size: "14",
                font_weight: "600",
                "UiState / UiEvent Bridge"
            }
            text {
                x: "334",
                y: "108",
                fill: "var(--muted-foreground)",
                font_size: "11",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                "Host → UI: #[ui_state] + patches"
            }
            text {
                x: "334",
                y: "128",
                fill: "var(--muted-foreground)",
                font_size: "11",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                "UI → Host: #[ui_event] intent"
            }
            text {
                x: "334",
                y: "146",
                fill: "var(--muted-foreground)",
                font_size: "10.5",
                "rkyv zero-copy · with_permissions()"
            }

            rect {
                x: "614",
                y: "20",
                width: "250",
                height: "152",
                rx: "14",
                fill: "var(--card)",
                stroke: "var(--border)",
                stroke_width: "1.5",
            }
            text {
                x: "632",
                y: "46",
                fill: "var(--muted-foreground)",
                font_size: "10",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                letter_spacing: "1.2",
                "RENDERER-AGNOSTIC VIEWS"
            }
            text {
                x: "632",
                y: "70",
                fill: "var(--foreground)",
                font_size: "15",
                font_weight: "600",
                "Declarative Dioxus UI"
            }
            text {
                x: "632",
                y: "96",
                fill: "var(--muted-foreground)",
                font_size: "11.5",
                "Desktop: Wry Native WebView"
            }
            text {
                x: "632",
                y: "116",
                fill: "var(--muted-foreground)",
                font_size: "11.5",
                "Web: SSR + WASM Hydration"
            }
            text {
                x: "632",
                y: "136",
                fill: "var(--muted-foreground)",
                font_size: "11.5",
                "TUI: vmux_tui_dom · Mobile: iOS"
            }
            text {
                x: "632",
                y: "156",
                fill: "var(--muted-foreground)",
                font_size: "11",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                "vmux://ui/ component gallery"
            }

            rect {
                x: "16",
                y: "212",
                width: "548",
                height: "72",
                rx: "14",
                fill: "var(--card)",
                stroke: "var(--border)",
                stroke_width: "1.5",
            }
            text {
                x: "34",
                y: "236",
                fill: "var(--muted-foreground)",
                font_size: "10",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                letter_spacing: "1.2",
                "STATELESS IO BOUNDARY (src/driver/)"
            }
            text {
                x: "34",
                y: "258",
                fill: "var(--foreground)",
                font_size: "13.5",
                font_weight: "600",
                "TokioTask · IoTask · JobPlugin · ChannelSender<T> + Reactive Waker"
            }
            text {
                x: "34",
                y: "274",
                fill: "var(--muted-foreground)",
                font_size: "11",
                "Pure Input → Output off-thread IO/FFI · zero mutable domain state · never UpdateMode::Continuous"
            }

            rect {
                x: "614",
                y: "212",
                width: "250",
                height: "72",
                rx: "14",
                fill: "var(--card)",
                stroke: "var(--border)",
                stroke_width: "1.5",
            }
            text {
                x: "632",
                y: "236",
                fill: "var(--muted-foreground)",
                font_size: "10",
                font_family: "ui-monospace, SFMono-Regular, monospace",
                letter_spacing: "1.2",
                "HEADLESS & SERVICE"
            }
            text {
                x: "632",
                y: "258",
                fill: "var(--foreground)",
                font_size: "13.5",
                font_weight: "600",
                "CLI · Daemon · CI Tests"
            }
            text {
                x: "632",
                y: "274",
                fill: "var(--muted-foreground)",
                font_size: "11",
                "Same ECS graph · zero WebView deps"
            }

            g { class: "text-text-muted",
                line {
                    x1: "268",
                    y1: "80",
                    x2: "312",
                    y2: "80",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    marker_end: "url(#fw-arrow)",
                }
                line {
                    x1: "312",
                    y1: "116",
                    x2: "268",
                    y2: "116",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    marker_end: "url(#fw-arrow)",
                }
                line {
                    x1: "566",
                    y1: "80",
                    x2: "610",
                    y2: "80",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    marker_end: "url(#fw-arrow)",
                }
                line {
                    x1: "610",
                    y1: "116",
                    x2: "566",
                    y2: "116",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    marker_end: "url(#fw-arrow)",
                }
                line {
                    x1: "112",
                    y1: "174",
                    x2: "112",
                    y2: "208",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    marker_end: "url(#fw-arrow)",
                }
                line {
                    x1: "170",
                    y1: "208",
                    x2: "170",
                    y2: "174",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    marker_end: "url(#fw-arrow)",
                }
                line {
                    x1: "566",
                    y1: "248",
                    x2: "610",
                    y2: "248",
                    stroke: "currentColor",
                    stroke_width: "1.4",
                    stroke_dasharray: "4 3",
                }
            }
        }
    }
}

#[component]
pub fn EcsSection() -> Element {
    rsx! {
        section { id: "ecs-architecture", "data-framework": "ecs-architecture", class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{t(\"fw-ecs-title\")}"
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"fw-ecs-body\")}"
                    }
                }
                TryInVmuxButton {
                    url: run_prompt_deep_link(
                        "Inspect a Pure-Data Bevy ECS plugin in this repo showing Component data, private SystemSet phases, and stateless src/driver/ IO",
                    ),
                }
            }

            div { class: "mt-6 grid gap-4 sm:grid-cols-3",
                div { class: "rounded-xl border border-border bg-surface/50 p-4",
                    p { class: "font-mono text-xs font-medium text-text",
                        "{t(\"fw-ecs-layer-data-title\")}"
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-text-muted",
                        "{t(\"fw-ecs-layer-data-body\")}"
                    }
                }
                div { class: "rounded-xl border border-border bg-surface/50 p-4",
                    p { class: "font-mono text-xs font-medium text-text",
                        "{t(\"fw-ecs-layer-systems-title\")}"
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-text-muted",
                        "{t(\"fw-ecs-layer-systems-body\")}"
                    }
                }
                div { class: "rounded-xl border border-border bg-surface/50 p-4",
                    p { class: "font-mono text-xs font-medium text-text",
                        "{t(\"fw-ecs-layer-driver-title\")}"
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-text-muted",
                        "{t(\"fw-ecs-layer-driver-body\")}"
                    }
                }
            }

            div { class: "mt-6",
                CodeBlock {
                    label: "src/notes_plugin.rs".to_string(),
                    lang: "rust".to_string(),
                    code: PURE_DATA_ECS_CODE.to_string(),
                    toast: t("toast-code-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Create a new Pure-Data Bevy ECS plugin with Component data, chained SystemSet phases, and a stateless TokioTask driver",
                    )),
                }
            }
        }
    }
}

#[component]
pub fn StateAndEventsSection() -> Element {
    rsx! {
        section { id: "state-and-events", "data-framework": "state-and-events", class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{t(\"fw-state-title\")}"
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"fw-state-body\")}"
                    }
                }
                TryInVmuxButton { url: "vmux://debug/".to_string() }
            }

            div { class: "mt-5 flex flex-wrap items-center gap-2 rounded-xl border border-border bg-surface/60 px-4 py-3 font-mono text-[11px] text-text-muted",
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "Dioxus #[component]" }
                span { class: "text-text-faint", "— send_ui_event →" }
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "On<UiEvent<E>>" }
                span { class: "text-text-faint", "→" }
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "ECS Component" }
                span { class: "text-text-faint", "— UiStateWriter →" }
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "use_ui_state::<S>()" }
            }

            div { class: "mt-5 grid gap-4 sm:grid-cols-2",
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ipc-state-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ipc-state-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ipc-event-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ipc-event-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ipc-perms-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ipc-perms-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ipc-effects-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ipc-effects-body\")}" }
                }
            }

            TutorialFigure {
                src: "/screenshots/feature-inspector.png".to_string(),
                alt: "Live Bevy ECS Inspector showing active plugins, entities, timeline, and snapshots at vmux://debug/",
                caption: t("fw-state-caption"),
            }

            div { class: "mt-5",
                CodeBlock {
                    label: "examples/apps/desktop/counter.rs".to_string(),
                    lang: "rust".to_string(),
                    code: IPC_CONTRACT_CODE.to_string(),
                    toast: t("toast-code-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Run `vmux example desktop_counter` and explain how CounterUiState and CounterDelta flow through UiPlugin",
                    )),
                }
            }
        }
    }
}

#[component]
pub fn ExtendVmuxSection() -> Element {
    rsx! {
        section { id: "extend-vmux", "data-framework": "extend-vmux", class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{t(\"fw-extend-title\")}"
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"fw-extend-body\")}"
                    }
                }
                TryInVmuxButton { url: "vmux://workflows/".to_string() }
            }
            div { class: "mt-5 grid gap-4 sm:grid-cols-2 lg:grid-cols-3",
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ext-pages-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ext-pages-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ext-commands-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ext-commands-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ext-workflows-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ext-workflows-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ext-tools-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ext-tools-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ext-cli-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ext-cli-body\")}" }
                }
                div { class: "border-l-2 border-border pl-3.5",
                    p { class: "font-mono text-xs font-medium text-text", "{t(\"fw-ext-demos-title\")}" }
                    p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{t(\"fw-ext-demos-body\")}" }
                }
            }
            TutorialFigure {
                src: "/screenshots/feature-workflows.png".to_string(),
                alt: "Declarative feature.ron workflows running live inside Vmux at vmux://workflows/",
                caption: t("fw-extend-caption"),
            }
            div { class: "mt-5 grid gap-5",
                CodeBlock {
                    label: "src/feature.ron".to_string(),
                    lang: "rust".to_string(),
                    code: FEATURE_RON_CODE.to_string(),
                    toast: t("toast-manifest-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Create a feature.ron manifest with a custom page, Chord shortcut, /slash workflow, MCP tool, CLI command, and demo entry",
                    )),
                }
                CodeBlock {
                    label: "src/lib.rs".to_string(),
                    lang: "rust".to_string(),
                    code: FEATURE_PLUGIN_CODE.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
        }
    }
}

#[component]
pub fn ExamplesSection() -> Element {
    rsx! {
        section { id: "examples", "data-framework": "examples", class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{t(\"fw-targets-title\")}"
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"fw-examples-body\")}"
                    }
                }
                TryInVmuxButton {
                    url: run_prompt_deep_link("Run `vmux example --list` and launch `vmux example desktop_counter --headless`"),
                }
            }
            p { class: "mt-3 font-mono text-xs text-text-faint",
                "{t(\"fw-targets-headless-tip\")}"
            }
            div { class: "mt-6 grid gap-4 sm:grid-cols-2",
                for example in CURATED_EXAMPLES {
                    ExampleCard { example }
                }
            }
        }
    }
}

#[component]
fn ExampleCard(example: &'static CuratedExample) -> Element {
    let command = format!("vmux example {}", example.name);
    rsx! {
        div { class: "flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
            img {
                src: "{example.screenshot}",
                alt: "{example.alt}",
                loading: "lazy",
                class: "block aspect-[16/10] w-full border-b border-border bg-bg object-cover",
            }
            div { class: "flex flex-1 flex-col justify-between gap-3 p-4",
                div {
                    div { class: "flex items-center justify-between gap-2",
                        div { class: "flex items-center gap-2",
                            span { class: "rounded-md border border-border bg-bg/70 px-1.5 py-0.5 font-mono text-[10px] font-medium uppercase tracking-[0.06em] text-text-muted",
                                "{example.target}"
                            }
                            span { class: "font-mono text-xs font-medium text-text", "{example.name}" }
                        }
                        TargetIcon { target: example.target }
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-text-muted", "{t(example.summary_key)}" }
                }
                div { class: "code-surface group flex items-center justify-between gap-2 rounded-lg border px-3 py-1.5",
                    code { class: "min-w-0 truncate font-mono text-[11px] text-[#f0f3f7]",
                        "{command}"
                    }
                    div { class: "flex shrink-0 items-center gap-1.5",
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
pub fn TestingSection() -> Element {
    rsx! {
        section { id: "testing", "data-framework": "testing", class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        "{t(\"fw-test-title\")}"
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"fw-test-body\")}"
                    }
                }
                TryInVmuxButton { url: "vmux://ui/".to_string() }
            }

            div { class: "mt-6 grid gap-4 sm:grid-cols-2",
                div { class: "flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
                    img {
                        src: "/screenshots/feature-inspector.png",
                        alt: "Live Bevy ECS Inspector showing entities, snapshots, and diffs at vmux://debug/",
                        loading: "lazy",
                        class: "block aspect-[16/10] w-full border-b border-border bg-bg object-cover",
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
                div { class: "flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
                    img {
                        src: "/screenshots/feature-ui-gallery.png",
                        alt: "Interactive UI Component Gallery at vmux://ui/ across Light, Dark, and all 6 themes",
                        loading: "lazy",
                        class: "block aspect-[16/10] w-full border-b border-border bg-bg object-cover",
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

            div { class: "mt-6 grid gap-5",
                CodeBlock {
                    label: "tests/headless_counter.rs".to_string(),
                    lang: "rust".to_string(),
                    code: HEADLESS_TEST_CODE.to_string(),
                    toast: t("toast-code-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Write a deterministic headless Bevy ECS integration test using WindowHostConfig::headless() and Clock::fake()",
                    )),
                }
                CodeBlock {
                    label: t("fw-test-loop-title").to_string(),
                    lang: "bash".to_string(),
                    code: CLI_DEV_LOOP.to_string(),
                    toast: t("toast-cli-copied").to_string(),
                    try_url: Some(run_prompt_deep_link("Run `vmux dx demo --validate-only` and `vmux dx test sdk`")),
                }
            }
        }
    }
}

#[component]
pub fn LicensingSection() -> Element {
    rsx! {
        section { id: "licensing", "data-framework": "licensing", class: "scroll-mt-24 py-12 sm:py-16",
            div { id: "crates", class: "scroll-mt-24",
                h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                    "{t(\"fw-crates-title\")}"
                }
                p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                    "{t(\"fw-crates-body\")}"
                }
                div { class: "mt-5 overflow-x-auto rounded-xl border border-border",
                    table { class: "w-full border-collapse text-left text-xs sm:text-sm",
                        thead { class: "border-b border-border bg-surface/70 font-mono text-[11px] uppercase tracking-[0.08em] text-text-faint",
                            tr {
                                th { class: "px-4 py-2.5 font-medium", "{t(\"fw-crates-col-crate\")}" }
                                th { class: "px-4 py-2.5 font-medium", "{t(\"fw-crates-col-owns\")}" }
                                th { class: "px-4 py-2.5 font-medium", "{t(\"fw-crates-col-when\")}" }
                            }
                        }
                        tbody { class: "divide-y divide-border",
                            for row in SDK_CRATES {
                                tr { class: "bg-bg/40",
                                    td { class: "whitespace-nowrap px-4 py-2.5 font-mono text-xs font-medium text-text",
                                        "{row.name}"
                                    }
                                    td { class: "px-4 py-2.5 text-xs leading-relaxed text-text-muted",
                                        "{t(row.owns_key)}"
                                    }
                                    td { class: "px-4 py-2.5 text-xs leading-relaxed text-text-faint",
                                        "{t(row.when_key)}"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "mt-8",
                h3 { class: "text-lg font-semibold tracking-[-0.01em] text-text",
                    "{t(\"dx-license-kicker\")}"
                }
                div { class: "mt-4 grid gap-4 sm:grid-cols-2",
                    div { class: "rounded-xl border border-border bg-surface/60 p-5",
                        p { class: "font-mono text-xs uppercase tracking-[0.12em] text-link",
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

            div { class: "mt-6 flex flex-wrap items-center gap-x-5 gap-y-2 text-sm",
                TryInVmuxButton {
                    url: run_prompt_deep_link(
                        "Inspect crates/sdk/vmux_sdk/Cargo.toml and list available MIT / Apache-2.0 Cargo features",
                    ),
                }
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
}
