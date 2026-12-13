use dioxus::prelude::*;

use crate::i18n::t;
use crate::markdown;
use crate::site::CopyButton;

use super::CodeBlock;
use super::sections::ClientSwitcherBar;

const RUST_QS_CMD: &str = "vmux new counter_app --template desktop\ncd counter_app\nvmux serve";

const RUST_QS_CARGO: &str = r#"[package]
name = "counter_app"
version = "0.1.0"
edition = "2024"

[dependencies]
bevy_ecs = "0.18"
dioxus = "0.7"
vmux_sdk = { version = "0.0.35", features = ["window-native", "ui"] }"#;

pub(super) const RUST_QS_MAIN: &str =
    include_str!("../../../examples/tests/sdk_docs/quickstart_desktop.rs");

pub(super) const RUST_QS_COUNTER: &str =
    include_str!("../../../examples/tests/sdk_docs/quickstart_desktop/counter.rs");

pub(super) const RUST_QS_VIEW: &str =
    include_str!("../../../examples/tests/sdk_docs/quickstart_desktop/view.rs");

const JS_QS_CMD: &str =
    "vmux init --js\nvmux serve\n# Or try the built-in JS Todo example:\nvmux example js_todo";

const JS_QS_CARGO: &str = r#"[package]
name = "counter_host"
version = "0.1.0"
edition = "2024"

[dependencies]
bevy_ecs = "0.18"
vmux_sdk = { version = "0.0.35", features = ["http-server", "runner", "ui-bridge"] }"#;

pub(super) const JS_QS_HOST: &str =
    include_str!("../../../examples/tests/sdk_docs/quickstart_js.rs");

const JS_QS_UI: &str = r#"import { createVmuxClient, defineUiEvent, defineUiState } from "@vmux/sdk";
import { VmuxProvider, useSendUiEvent, useUiState } from "@vmux/sdk/react";

const CounterUiState = defineUiState({
  id: "counter_ui_state@1",
  initial: { count: 0, locked: false },
});
const IncrementCounter = defineUiEvent({ id: "increment_counter@1" });
const ToggleLock = defineUiEvent({ id: "toggle_lock@1" });
const client = createVmuxClient({ baseUrl: "http://127.0.0.1:3030" });

function CounterView() {
  const state = useUiState(CounterUiState);
  const increment = useSendUiEvent(IncrementCounter);
  const toggleLock = useSendUiEvent(ToggleLock);

  return (
    <div>
      <p>Count: {state.count}</p>
      <button disabled={state.locked} onClick={() => increment({ delta: 1 })}>
        +1
      </button>
      <button onClick={() => toggleLock({})}>
        {state.locked ? "Unlock" : "Lock"}
      </button>
    </div>
  );
}

export function App() {
  return (
    <VmuxProvider client={client}>
      <CounterView />
    </VmuxProvider>
  );
}"#;

pub(super) const HOST_UI_DIOXUS: &str =
    include_str!("../../../examples/tests/sdk_docs/state_and_events_ui.rs");

const HOST_UI_REACT: &str = r#"import { createVmuxClient, defineUiEvent, defineUiState } from "@vmux/sdk";
import { VmuxProvider, useSendUiEvent, useUiState } from "@vmux/sdk/react";

type CounterState = {
  count: number;
  locked: boolean;
};

const CounterUiState = defineUiState<CounterState>({
  id: "counter_ui_state@1",
  initial: { count: 0, locked: false },
});
const IncrementCounter = defineUiEvent<{ delta: number }>({ id: "increment_counter@1" });
const ToggleLock = defineUiEvent<Record<string, never>>({ id: "toggle_lock@1" });
const client = createVmuxClient({ baseUrl: "http://127.0.0.1:3030" });

export function CounterPage() {
  const state = useUiState(CounterUiState);
  const increment = useSendUiEvent(IncrementCounter);
  const toggleLock = useSendUiEvent(ToggleLock);

  return (
    <VmuxProvider client={client}>
      <p>Count: {state.count}</p>
      <button disabled={state.locked} onClick={() => increment({ delta: 1 })}>
        +1
      </button>
      <button onClick={() => toggleLock({})}>
        {state.locked ? "Unlock" : "Lock"}
      </button>
    </VmuxProvider>
  );
}"#;

const HOST_UI_VANILLA: &str = r#"import { createVmuxClient, defineUiEvent, defineUiState } from "@vmux/sdk";

const CounterUiState = defineUiState({
  id: "counter_ui_state@1",
  initial: { count: 0, locked: false },
});
const IncrementCounter = defineUiEvent({ id: "increment_counter@1" });

const client = createVmuxClient();
client.subscribe(CounterUiState, (state) => {
  console.log("Count:", state.count, "Locked:", state.locked);
});

await client.ready();
await client.send(IncrementCounter, { delta: 1 });"#;

#[derive(Clone, PartialEq)]
struct CodeTabFile {
    path: &'static str,
    lang: &'static str,
    code: &'static str,
}

#[component]
fn CodeFileTabs(files: Vec<CodeTabFile>, aria_label: &'static str) -> Element {
    let mut active = use_signal(|| 0usize);
    let current = active().min(files.len().saturating_sub(1));
    let active_file = &files[current];
    let clean_code = active_file.code.trim_end();
    let html = markdown::highlight_code(active_file.lang, clean_code);

    rsx! {
        div { class: "code-surface group relative overflow-hidden rounded-xl border transition-colors duration-200",
            div { class: "flex items-center justify-between gap-2 border-b border-white/10 bg-white/[0.03] px-2 pt-1.5",
                div {
                    role: "tablist",
                    aria_label: "{aria_label}",
                    class: "flex min-w-0 flex-1 items-center gap-0.5 overflow-x-auto",
                    for (idx, file) in files.iter().enumerate() {
                        button {
                            key: "{file.path}",
                            r#type: "button",
                            role: "tab",
                            aria_selected: if idx == current { "true" } else { "false" },
                            class: if idx == current {
                                "shrink-0 cursor-pointer rounded-t-lg border border-b-0 border-white/12 bg-[#14161a] px-3 py-1.5 font-mono text-xs font-medium text-[#f0f3f7] transition-colors"
                            } else {
                                "shrink-0 cursor-pointer rounded-t-lg border border-transparent px-3 py-1.5 font-mono text-xs text-[#9ca3af] transition-colors hover:bg-white/[0.04] hover:text-[#e5e7eb]"
                            },
                            onclick: move |_| active.set(idx),
                            "{file.path}"
                        }
                    }
                }
                div { class: "shrink-0 pb-1.5 pr-2",
                    CopyButton {
                        text: clean_code.to_string(),
                        toast_message: t("toast-code-copied").to_string(),
                        dark_surface: true,
                    }
                }
            }
            pre { class: "m-0 overflow-x-auto p-4",
                code {
                    class: "font-mono text-xs leading-relaxed sm:text-sm",
                    dangerous_inner_html: "{html}",
                }
            }
        }
    }
}

#[component]
pub fn QuickstartTrackSwitcher() -> Element {
    let mut active = use_signal(|| 0usize);
    let current = active().min(1);

    let rust_files = vec![
        CodeTabFile {
            path: "src/main.rs",
            lang: "rust",
            code: RUST_QS_MAIN,
        },
        CodeTabFile {
            path: "src/counter.rs",
            lang: "rust",
            code: RUST_QS_COUNTER,
        },
        CodeTabFile {
            path: "src/view.rs",
            lang: "rust",
            code: RUST_QS_VIEW,
        },
        CodeTabFile {
            path: "Cargo.toml",
            lang: "toml",
            code: RUST_QS_CARGO,
        },
    ];

    let js_files = vec![
        CodeTabFile {
            path: "src/main.rs",
            lang: "rust",
            code: JS_QS_HOST,
        },
        CodeTabFile {
            path: "src/App.tsx",
            lang: "tsx",
            code: JS_QS_UI,
        },
        CodeTabFile {
            path: "Cargo.toml",
            lang: "toml",
            code: JS_QS_CARGO,
        },
    ];

    rsx! {
        div { class: "mt-6 space-y-4",
            ClientSwitcherBar {
                clients: vec!["Dioxus Rust UI", "React / JS UI (@vmux/sdk)"],
                active: current,
                onselect: move |idx| active.set(idx),
            }
            if !cfg!(target_arch = "wasm32") || current == 0 {
                div { class: if current == 0 { "space-y-4" } else { "hidden" },
                    CodeBlock {
                        label: "Terminal".to_string(),
                        lang: "bash".to_string(),
                        code: RUST_QS_CMD.to_string(),
                        toast: t("toast-command-copied").to_string(),
                    }
                    CodeFileTabs {
                        files: rust_files,
                        aria_label: "Rust Counter app files",
                    }
                }
            }
            if !cfg!(target_arch = "wasm32") || current == 1 {
                div { class: if current == 1 { "space-y-4" } else { "hidden" },
                    CodeBlock {
                        label: "Terminal".to_string(),
                        lang: "bash".to_string(),
                        code: JS_QS_CMD.to_string(),
                        toast: t("toast-command-copied").to_string(),
                    }
                    CodeFileTabs {
                        files: js_files,
                        aria_label: "React and Rust Counter app files",
                    }
                }
            }
        }
    }
}

#[component]
pub fn HostUiTrackSwitcher() -> Element {
    let mut active = use_signal(|| 0usize);
    let current = active().min(2);

    rsx! {
        div { class: "mt-5 space-y-4",
            ClientSwitcherBar {
                clients: vec!["Rust Dioxus (rkyv)", "React (@vmux/sdk/react)", "Vanilla JS (@vmux/sdk)"],
                active: current,
                onselect: move |idx| active.set(idx),
            }
            if !cfg!(target_arch = "wasm32") || current == 0 {
                div { class: if current == 0 { "block" } else { "hidden" },
                    CodeBlock {
                        label: "src/counter_view.rs (Binary rkyv wire)".to_string(),
                        lang: "rust".to_string(),
                        code: HOST_UI_DIOXUS.trim_end().to_string(),
                        toast: t("toast-code-copied").to_string(),
                    }
                }
            }
            if !cfg!(target_arch = "wasm32") || current == 1 {
                div { class: if current == 1 { "block" } else { "hidden" },
                    CodeBlock {
                        label: "src/CounterPage.tsx (JSON wire · WebPlugin)".to_string(),
                        lang: "tsx".to_string(),
                        code: HOST_UI_REACT.to_string(),
                        toast: t("toast-code-copied").to_string(),
                    }
                }
            }
            if !cfg!(target_arch = "wasm32") || current == 2 {
                div { class: if current == 2 { "block" } else { "hidden" },
                    CodeBlock {
                        label: "src/counter.js (Zero-dependency JS)".to_string(),
                        lang: "js".to_string(),
                        code: HOST_UI_VANILLA.to_string(),
                        toast: t("toast-code-copied").to_string(),
                    }
                }
            }
        }
    }
}
