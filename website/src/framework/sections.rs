use dioxus::prelude::*;

use crate::demos::ClientDemoVariant;
use crate::i18n::t;
use crate::lightbox::ExpandableImage;
use crate::markdown;
use crate::mdx::render::InlineText;
use crate::site::{
    CopyButton, FRAMEWORK_DOCS_URL, GITHUB_URL, TryInVmuxButton, run_prompt_deep_link,
};

use super::TargetIcon;

#[derive(PartialEq)]
struct CuratedExample {
    target: &'static str,
    name: &'static str,
    release_cmd: &'static str,
    summary_key: &'static str,
    code: &'static str,
}

const CURATED_EXAMPLES: &[CuratedExample] = &[
    CuratedExample {
        target: "Desktop",
        name: "desktop_counter",
        release_cmd: "vmux release --platform macos",
        summary_key: "dx-ex-desktop",
        code: "let config = WindowHostConfig::new(\"Vmux Counter\")\n    .size(480, 320)\n    .page_of::<CounterPageView>();\nApp::new()\n    .add_plugins((\n        DefaultPlugins.set(WindowHostPlugin::new(config)),\n        CounterPlugin,\n    ))\n    .run();",
    },
    CuratedExample {
        target: "Web",
        name: "web",
        release_cmd: "vmux release --platform web",
        summary_key: "dx-ex-web",
        code: "App::new()\n    .init_resource::<WebCounter>()\n    .add_plugins((\n        ServerPlugins,\n        WebPagePlugin::bind(addr).title(\"Vmux Web Client\"),\n    ))\n    .add_observer(handle_request)\n    .run();",
    },
    CuratedExample {
        target: "TUI",
        name: "tui",
        release_cmd: "vmux release --platform tui",
        summary_key: "dx-ex-tui",
        code: "let config = TuiHostConfig::new(\"Vmux TUI\").size(80, 18);\nApp::new()\n    .add_plugins((\n        MinimalPlugins,\n        FlexPlugin,\n        TuiFrameworkPlugin::new(config),\n        WorkspacePlugin,\n    ))\n    .run();",
    },
    CuratedExample {
        target: "Mobile",
        name: "mobile",
        release_cmd: "vmux bundle --platform ios",
        summary_key: "dx-ex-mobile",
        code: "impl Plugin for MobileClientPlugin {\n    fn build(&self, app: &mut App) {\n        app.add_plugins((\n            MinimalPlugins,\n            UiPlugin::<MobileShellUiState, SelectMobileTab>::default(),\n        ))\n        .add_observer(handle_tab_select);\n    }\n}",
    },
    CuratedExample {
        target: "Service",
        name: "service",
        release_cmd: "vmux release --platform service",
        summary_key: "dx-ex-service",
        code: "App::new()\n    .add_plugins((\n        ServerPlugins.set(HeadlessRunnerPlugin::default()),\n        DaemonServicePlugin { bind_addr },\n    ))\n    .run();",
    },
    CuratedExample {
        target: "JS/TS",
        name: "js_todo",
        release_cmd: "cd packages/vmux-js && npm test",
        summary_key: "dx-ex-js",
        code: "let surface = UiSurface::new(page, \"todo\").json();\nApp::new()\n    .add_plugins((\n        ServerPlugins,\n        HttpServerPlugin,\n        UiPlugin::<TodoUiState, AddTodo>::default(),\n        UiHttpBridgePlugin,\n    ))\n    .run();",
    },
];

#[component]
pub fn ArchitectureDiagram() -> Element {
    rsx! {
        svg {
            class: "block h-auto w-full min-w-[520px]",
            view_box: "0 0 800 286",
            fill: "none",
            role: "img",
            "aria-label": "Vmux Framework architecture: Host ECS (Entity + Component state, Systems & Observers behavior, External Drivers) connects via typed UiState and UiEvent to Dioxus Rust UI, React / JS UI, and Headless Service / CLI runtimes",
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
            rect { x: "24", y: "20", width: "260", height: "246", rx: "18", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "154", y: "52", text_anchor: "middle", fill: "var(--foreground)", font_size: "16.5", font_weight: "600", "Host ECS" }
            text { x: "154", y: "72", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12", "State & Systems (Bevy)" }
            rect { x: "48", y: "90", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "154", y: "110", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "600", "Entity + Component" }
            text { x: "154", y: "126", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Canonical State" }
            rect { x: "48", y: "148", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "154", y: "168", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "600", "Systems & Observers" }
            text { x: "154", y: "184", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Behavior · IoTask · TokioTask" }
            rect { x: "48", y: "206", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "154", y: "226", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "600", "External Drivers" }
            text { x: "154", y: "242", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "3rd-Party · OS · FFI Adapters" }

            rect { x: "516", y: "20", width: "260", height: "246", rx: "18", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "646", y: "52", text_anchor: "middle", fill: "var(--foreground)", font_size: "16.5", font_weight: "600", "Declarative UI & Headless" }
            text { x: "646", y: "72", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "12", "Render state or run headless" }
            rect { x: "540", y: "90", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "646", y: "110", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "600", "Dioxus Rust UI" }
            text { x: "646", y: "126", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Desktop · Web · TUI · Mobile" }
            rect { x: "540", y: "148", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "646", y: "168", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "600", "React / JS UI" }
            text { x: "646", y: "184", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "@vmux/sdk · Vite · Next.js" }
            rect { x: "540", y: "206", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "646", y: "226", text_anchor: "middle", fill: "var(--foreground)", font_size: "12.5", font_weight: "600", "Service & Headless" }
            text { x: "646", y: "242", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Service · CLI · Tests" }

            g { class: "text-text-muted",
                line { x1: "288", y1: "122", x2: "508", y2: "122", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#fw-arrow)" }
                line { x1: "508", y1: "164", x2: "288", y2: "164", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#fw-arrow)" }
            }
            rect { x: "352", y: "108", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "125", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiState" }
            rect { x: "352", y: "151", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "168", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiEvent" }
            text { x: "400", y: "202", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", font_family: "ui-monospace, SFMono-Regular, monospace", "rkyv · JSON" }
        }
    }
}

#[component]
pub fn IpcFlowDiagram() -> Element {
    rsx! {
        svg {
            class: "block h-auto w-full min-w-[520px]",
            view_box: "0 0 800 184",
            fill: "none",
            role: "img",
            "aria-label": "UI clients send typed UiEvent intents to Host ECS observers, which update canonical ECS components and push read-only UiState snapshots back through UiStateWriter",
            defs {
                marker {
                    id: "ipc-arrow",
                    view_box: "0 0 10 10",
                    ref_x: "8",
                    ref_y: "5",
                    marker_width: "6",
                    marker_height: "6",
                    orient: "auto-start-reverse",
                    path { d: "M 0 1 L 10 5 L 0 9 z", fill: "currentColor" }
                }
            }
            rect { x: "24", y: "18", width: "260", height: "148", rx: "18", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "154", y: "50", text_anchor: "middle", fill: "var(--foreground)", font_size: "16", font_weight: "600", "UI Client" }
            text { x: "154", y: "70", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11.5", "Dioxus · React · Vanilla JS" }
            rect { x: "48", y: "88", width: "212", height: "56", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "154", y: "112", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "use_ui_state / useUiState" }
            text { x: "154", y: "130", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Render & emit user intent" }

            rect { x: "516", y: "18", width: "260", height: "148", rx: "18", fill: "var(--card)", stroke: "var(--border)", stroke_width: "1.5" }
            text { x: "646", y: "50", text_anchor: "middle", fill: "var(--foreground)", font_size: "16", font_weight: "600", "Host ECS" }
            text { x: "646", y: "70", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11.5", "Bevy World" }
            rect { x: "540", y: "84", width: "212", height: "30", rx: "8", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "646", y: "103", text_anchor: "middle", fill: "var(--foreground)", font_size: "11.5", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "On<UiEvent<E>> → ECS State" }
            rect { x: "540", y: "122", width: "212", height: "30", rx: "8", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "646", y: "141", text_anchor: "middle", fill: "var(--foreground)", font_size: "11.5", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiStateWriter<S>" }

            g { class: "text-text-muted",
                line { x1: "288", y1: "72", x2: "508", y2: "72", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#ipc-arrow)" }
                line { x1: "508", y1: "116", x2: "288", y2: "116", stroke: "currentColor", stroke_width: "1.6", marker_end: "url(#ipc-arrow)" }
            }
            rect { x: "352", y: "58", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "75", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiEvent" }
            rect { x: "352", y: "103", width: "96", height: "26", rx: "13", fill: "var(--muted)", stroke: "var(--input)", stroke_width: "1.2" }
            text { x: "400", y: "120", text_anchor: "middle", fill: "var(--foreground)", font_size: "12", font_family: "ui-monospace, SFMono-Regular, monospace", font_weight: "500", "UiState" }
            text { x: "400", y: "152", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", font_family: "ui-monospace, SFMono-Regular, monospace", "Typed · Permission-gated" }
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
            text { x: "154", y: "139", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Embedded Desktop · Local Service" }
            rect { x: "48", y: "162", width: "212", height: "46", rx: "10", fill: "var(--muted)", stroke: "var(--border)", stroke_width: "1" }
            text { x: "154", y: "183", text_anchor: "middle", fill: "var(--foreground)", font_size: "13", font_weight: "600", "Cloud" }
            text { x: "154", y: "199", text_anchor: "middle", fill: "var(--muted-foreground)", font_size: "11", "Cloud Service · Linux Container" }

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
    command: &'static str,
    preview_label: &'static str,
    preview_lines: &'static [&'static str],
}

const WORKFLOW_STEPS: &[WorkflowStepSpec] = &[
    WorkflowStepSpec {
        head_key: "fw-wf-s1-head",
        detail_key: "fw-wf-s1-detail",
        command: "vmux new todo_app --template desktop && cd todo_app",
        preview_label: "todo_app/",
        preview_lines: &[
            "$ vmux new todo_app --template desktop",
            "Created desktop Vmux Framework app 'todo_app' at ./todo_app",
            "  .gitignore",
            "  Cargo.toml",
            "  vmux.toml",
            "  assets/",
            "  src/main.rs",
        ],
    },
    WorkflowStepSpec {
        head_key: "fw-wf-s2-head",
        detail_key: "fw-wf-s2-detail",
        command: "vmux serve",
        preview_label: "Terminal · vmux serve",
        preview_lines: &[
            "$ vmux serve --help",
            "Serve a Vmux Framework app or the website with live reload",
            "",
            "Usage: vmux serve [OPTIONS] [BRANCH] [-- [ARGS]...]",
            "  -P, --platform <platform>  [desktop, web, tui, mobile, service]",
            "      --release              Build and serve in release mode",
            "      --root <PATH>          Project or workspace root path",
        ],
    },
    WorkflowStepSpec {
        head_key: "fw-wf-s3-head",
        detail_key: "fw-wf-s3-detail",
        command: "vmux test && vmux lint",
        preview_label: "Terminal · vmux test && vmux lint",
        preview_lines: &[
            "$ vmux test --help",
            "Run Rust tests",
            "Usage: vmux test [OPTIONS] [BRANCH] [-- [forward]...]",
            "",
            "$ vmux lint --help",
            "Check formatting and Rust lints",
            "Usage: vmux lint [OPTIONS] [BRANCH] [-- [forward]...]",
        ],
    },
    WorkflowStepSpec {
        head_key: "fw-wf-s4-head",
        detail_key: "fw-wf-s4-detail",
        command: "vmux release --platform macos",
        preview_label: "Terminal · vmux release --platform macos",
        preview_lines: &[
            "$ vmux release --help",
            "Format-check, test, and package a release Vmux Framework artifact",
            "",
            "Usage: vmux release [OPTIONS]",
            "  -P, --platform <platform>  [desktop, web, macos, linux, windows, ios, tui, service]",
            "      --skip-checks          Skip formatting and test checks before bundling",
            "      --root <PATH>          Project or workspace root path",
        ],
    },
];

#[component]
fn TerminalOutputLine(line: &'static str) -> Element {
    if let Some(cmd) = line.strip_prefix("$ ") {
        rsx! {
            span { class: "block",
                span { class: "select-none text-white/40", "$ " }
                span { class: "text-[#f0f3f7]", "{cmd}" }
            }
        }
    } else if line.is_empty() {
        rsx! { span { class: "block h-3" } }
    } else {
        rsx! {
            span { class: "block text-[#9ca3af]", "{line}" }
        }
    }
}

#[component]
pub fn ExtendWorkflowSteps() -> Element {
    let mut active_step = use_signal(|| 0usize);
    let current = active_step().min(WORKFLOW_STEPS.len().saturating_sub(1));
    let step = &WORKFLOW_STEPS[current];

    rsx! {
        div { class: "mt-6 grid gap-6 lg:grid-cols-[minmax(0,1fr)_19rem] lg:items-start",
            div { class: "space-y-3",
                div { class: "code-surface overflow-hidden rounded-xl border",
                    div { class: "flex items-center justify-between border-b border-white/10 bg-white/[0.03] px-4 py-2 font-mono text-xs text-[#9ca3af]",
                        span { "{step.preview_label}" }
                        span { class: "text-[11px] text-white/40", "0{current + 1} / 0{WORKFLOW_STEPS.len()}" }
                    }
                    pre { class: "m-0 min-h-[12rem] overflow-x-auto p-4",
                        code {
                            key: "wf-preview-{current}",
                            class: "animate-panel-reveal block font-mono text-xs leading-relaxed sm:text-[13px]",
                            for line in step.preview_lines {
                                TerminalOutputLine { line }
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
                            class: "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:rounded-r-lg focus-visible:bg-surface/80",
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
                                        InlineText { text: t(item.head_key).to_string() }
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
pub fn ClientSwitcherBar(
    clients: Vec<&'static str>,
    active: usize,
    onselect: EventHandler<usize>,
) -> Element {
    rsx! {
        div {
            role: "tablist",
            aria_label: "Client target",
            class: "inline-flex flex-wrap items-center gap-1 rounded-xl border border-border bg-surface/70 p-1",
            for (idx, label) in clients.into_iter().enumerate() {
                button {
                    r#type: "button",
                    role: "tab",
                    aria_selected: if idx == active { "true" } else { "false" },
                    class: if idx == active {
                        "inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-bg px-2.5 py-1 text-xs font-medium text-text shadow-xs transition-colors"
                    } else {
                        "inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium text-text-muted transition-colors hover:text-text"
                    },
                    onclick: move |_| onselect.call(idx),
                    TargetIcon { target: label }
                    span { "{label}" }
                }
            }
        }
    }
}

#[component]
pub fn ClientVariantStage(variant: ClientDemoVariant) -> Element {
    rsx! {
        div { class: "space-y-3",
            if let Some(src) = variant.screenshot.as_deref() {
                ExpandableImage {
                    key: "{src}",
                    src: src.to_string(),
                    alt: variant.alt.clone(),
                    class: "animate-panel-reveal block h-auto w-full".to_string(),
                }
            } else {
                div { class: "code-surface overflow-hidden rounded-xl border",
                    div { class: "flex items-center justify-between border-b border-white/10 bg-white/[0.03] px-4 py-2 font-mono text-xs text-[#9ca3af]",
                        span { "{variant.client.label()} · {variant.alt}" }
                    }
                    pre { class: "m-0 min-h-[12rem] overflow-x-auto p-4",
                        code { class: "block font-mono text-xs leading-relaxed sm:text-[13px]",
                            for line in variant.preview_lines.iter() {
                                if let Some(cmd) = line.strip_prefix("$ ") {
                                    span { class: "block",
                                        span { class: "select-none text-white/40", "$ " }
                                        span { class: "text-[#f0f3f7]", "{cmd}" }
                                    }
                                } else if line.is_empty() {
                                    span { class: "block h-3" }
                                } else {
                                    span { class: "block text-[#9ca3af]", "{line}" }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(command) = variant.command.as_deref() {
                div { class: "code-surface group group/try relative flex items-center gap-2 rounded-xl border px-4 py-2.5",
                    span { class: "select-none font-mono text-xs text-white/40", "$" }
                    code { class: "min-w-0 flex-1 truncate font-mono text-xs text-[#f0f3f7] sm:text-sm",
                        "{command}"
                    }
                    div { class: "pointer-events-none absolute right-2 top-1/2 flex -translate-y-1/2 items-center gap-1.5 rounded-md bg-[#14161a]/95 pl-2 opacity-0 backdrop-blur-sm transition-opacity duration-150 group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100",
                        CopyButton {
                            text: command.to_string(),
                            toast_message: t("toast-command-copied").to_string(),
                            dark_surface: true,
                        }
                        TryInVmuxButton { url: run_prompt_deep_link(command) }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ExamplesGrid() -> Element {
    let mut active_idx = use_signal(|| 0usize);
    let current = active_idx().min(CURATED_EXAMPLES.len().saturating_sub(1));
    let labels: Vec<&'static str> = CURATED_EXAMPLES.iter().map(|e| e.target).collect();

    rsx! {
        div { class: "mt-6 space-y-4",
            ClientSwitcherBar {
                clients: labels,
                active: current,
                onselect: move |idx| active_idx.set(idx),
            }
            for (idx, example) in CURATED_EXAMPLES.iter().enumerate() {
                div { class: if idx == current { "block" } else { "hidden" },
                    ExampleCard { example }
                }
            }
        }
    }
}

#[component]
fn ExampleCard(example: &'static CuratedExample) -> Element {
    let command = if example.name == "js_todo" {
        "cargo run --manifest-path examples/Cargo.toml --features js-sdk --example js_todo"
            .to_string()
    } else {
        format!("vmux example {}", example.name)
    };
    let source_path = if example.name == "js_todo" {
        "examples/apps/desktop/js_todo.rs".to_string()
    } else {
        format!("examples/apps/{}.rs", example.name)
    };
    let highlighted = markdown::highlight_code("rust", example.code);
    rsx! {
        div { class: "flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
            div { class: "code-surface border-b border-border/80 px-4 py-3.5",
                div { class: "mb-2 flex items-center justify-between font-mono text-[11px] text-[#9ca3af]",
                    span { "{source_path}" }
                    CopyButton {
                        text: example.code.to_string(),
                        toast_message: t("toast-code-copied").to_string(),
                        dark_surface: true,
                    }
                }
                pre { class: "m-0 overflow-x-auto",
                    code {
                        class: "font-mono text-xs leading-relaxed",
                        dangerous_inner_html: "{highlighted}",
                    }
                }
            }
            div { class: "flex flex-1 flex-col justify-between gap-3 p-4",
                p { class: "text-xs leading-relaxed text-text-muted sm:text-sm",
                    InlineText { text: t(example.summary_key).to_string() }
                }
                div { class: "grid gap-2 sm:grid-cols-2",
                    div { class: "code-surface group group/try relative flex items-center gap-2 rounded-lg border px-3 py-2",
                        span { class: "select-none font-mono text-[11px] text-white/40", "$" }
                        code { class: "min-w-0 flex-1 truncate font-mono text-xs text-[#f0f3f7]",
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
                    div { class: "code-surface group group/try relative flex items-center gap-2 rounded-lg border px-3 py-2",
                        span { class: "select-none font-mono text-[11px] text-white/40", "$" }
                        code { class: "min-w-0 flex-1 truncate font-mono text-xs text-[#f0f3f7]",
                            "{example.release_cmd}"
                        }
                        div { class: "pointer-events-none absolute right-1.5 top-1/2 flex -translate-y-1/2 items-center gap-1.5 rounded-md bg-[#14161a]/95 pl-2 opacity-0 backdrop-blur-sm transition-opacity duration-150 group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100",
                            CopyButton {
                                text: example.release_cmd.to_string(),
                                toast_message: t("toast-command-copied").to_string(),
                                dark_surface: true,
                            }
                            TryInVmuxButton { url: run_prompt_deep_link(example.release_cmd) }
                        }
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
                        p { class: "mt-1 text-xs leading-relaxed text-text-muted",
                            InlineText { text: t("fw-test-debug-body").to_string() }
                        }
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
                        p { class: "mt-1 text-xs leading-relaxed text-text-muted",
                            InlineText { text: t("fw-test-gallery-body").to_string() }
                        }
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
