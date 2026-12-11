use dioxus::prelude::*;

use crate::i18n::t;
use crate::site::run_prompt_deep_link;

use super::CodeBlock;
use super::sections::ClientSwitcherBar;

const RUST_QS_CMD: &str = "vmux new todo_app --template desktop\ncd todo_app\nvmux serve";

const RUST_QS_HOST: &str = r#"use bevy_ecs::prelude::*;
use vmux_sdk::prelude::*;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(
                WindowHostConfig::new("Todo")
                    .size(960, 640)
                    .page_of::<TodoCounter>(),
            )),
            UiPlugin::<TodoUiState, AddTodo>::default(),
        ))
        .add_observer(on_add_todo)
        .run();
}"#;

const RUST_QS_UI: &str = r#"use dioxus::prelude::*;
use vmux_sdk::prelude::*;

#[page(url = "app://todo/", title = "Todo", states = [TodoUiState], events = [AddTodo])]
#[component]
pub fn TodoCounter() -> Element {
    let state = use_ui_state::<TodoUiState>().state;
    rsx! {
        button {
            onclick: move |_| {
                let _ = send_ui_event(&AddTodo { title: "Ship v1".into() });
            },
            "Remaining: {state.read().remaining}"
        }
    }
}"#;

const JS_QS_CMD: &str = "npm install @vmux/sdk\ncargo run --manifest-path examples/Cargo.toml --features js-sdk --example js_todo";

const JS_QS_HOST: &str = r#"use vmux_sdk::ecs::{UiPlugin, UiSurface};
use vmux_sdk::http::{HttpServerPlugin, UiHttpBridgePlugin};
use vmux_sdk::prelude::*;

App::new()
    .add_plugins((
        ServerPlugins,
        HttpServerPlugin,
        UiPlugin::<TodoUiState, AddTodo>::default(),
        UiHttpBridgePlugin,
    ))
    .add_observer(on_add_todo)
    .run();"#;

const JS_QS_UI: &str = r#"import { createVmuxClient, defineUiEvent, defineUiState } from "@vmux/sdk";
import { VmuxProvider, useSendUiEvent, useUiState } from "@vmux/sdk/react";

const TodoUiState = defineUiState({
  id: "todo_ui_state@1",
  initial: { items: [], remaining: 0 },
});
const AddTodo = defineUiEvent({ id: "add_todo@1" });
const client = createVmuxClient();

function TodoCounter() {
  const state = useUiState(TodoUiState);
  const addTodo = useSendUiEvent(AddTodo);

  return (
    <button onClick={() => addTodo({ title: "Ship v1" })}>
      Remaining: {state.remaining}
    </button>
  );
}

export function App() {
  return (
    <VmuxProvider client={client}>
      <TodoCounter />
    </VmuxProvider>
  );
}"#;

const HOST_UI_DIOXUS: &str = r#"#[component]
fn TodoPageView() -> Element {
    let binding = use_ui_state::<TodoUiState>();
    let state = binding.state.read();
    rsx! {
        ul {
            for row in &state.items {
                li { "{row.title}" }
            }
        }
        button {
            onclick: move |_| {
                let _ = send_ui_event(&AddTodo { title: "Ship v1".into() });
            },
            "Add task"
        }
    }
}"#;

const HOST_UI_REACT: &str = r#"import { createVmuxClient, defineUiEvent, defineUiState } from "@vmux/sdk";
import { VmuxProvider, useSendUiEvent, useUiState } from "@vmux/sdk/react";

type TodoState = {
  items: { id: number; title: string; done: boolean }[];
  remaining: number;
};

const TodoUiState = defineUiState<TodoState>({
  id: "todo_ui_state@1",
  initial: { items: [], remaining: 0 },
});
const AddTodo = defineUiEvent<{ title: string }>({ id: "add_todo@1" });
const client = createVmuxClient({ baseUrl: "http://127.0.0.1:3030" });

export function TodoPage() {
  const state = useUiState(TodoUiState);
  const addTodo = useSendUiEvent(AddTodo);

  return (
    <VmuxProvider client={client}>
      <ul>
        {state.items.map((row) => (
          <li key={row.id}>{row.title}</li>
        ))}
      </ul>
      <button onClick={() => addTodo({ title: "Ship v1" })}>
        Add task
      </button>
    </VmuxProvider>
  );
}"#;

const HOST_UI_VANILLA: &str = r#"import { createVmuxClient, defineUiEvent, defineUiState } from "@vmux/sdk";

const TodoUiState = defineUiState({
  id: "todo_ui_state@1",
  initial: { items: [], remaining: 0 },
});
const AddTodo = defineUiEvent({ id: "add_todo@1" });

const client = createVmuxClient();
client.subscribe(TodoUiState, (state) => {
  console.log("Remaining:", state.remaining, state.items);
});

await client.ready();
await client.send(AddTodo, { title: "Ship v1" });"#;

#[component]
pub fn QuickstartTrackSwitcher() -> Element {
    let mut active = use_signal(|| 0usize);
    let current = active().min(1);

    rsx! {
        div { class: "mt-6 space-y-4",
            ClientSwitcherBar {
                clients: vec!["Dioxus Rust UI", "React / JS UI (@vmux/sdk)"],
                active: current,
                onselect: move |idx| active.set(idx),
            }
            div { class: if current == 0 { "space-y-4" } else { "hidden" },
                CodeBlock {
                    label: "Terminal".to_string(),
                    lang: "bash".to_string(),
                    code: RUST_QS_CMD.to_string(),
                    toast: t("toast-command-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Scaffold a new Vmux SDK app with `vmux new todo_app --template desktop` and run `vmux serve`",
                    )),
                }
                CodeBlock {
                    label: "src/main.rs (Rust Bevy ECS Host · Binary rkyv)".to_string(),
                    lang: "rust".to_string(),
                    code: RUST_QS_HOST.to_string(),
                    toast: t("toast-code-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Run `vmux example desktop_counter` to launch a minimal Vmux SDK desktop app",
                    )),
                }
                CodeBlock {
                    label: "src/view.rs (Dioxus Rust UI)".to_string(),
                    lang: "rust".to_string(),
                    code: RUST_QS_UI.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
            div { class: if current == 1 { "space-y-4" } else { "hidden" },
                CodeBlock {
                    label: "Terminal".to_string(),
                    lang: "bash".to_string(),
                    code: JS_QS_CMD.to_string(),
                    toast: t("toast-command-copied").to_string(),
                    try_url: Some(run_prompt_deep_link(
                        "Run `cargo run --manifest-path examples/Cargo.toml --features js-sdk --example js_todo` and open http://127.0.0.1:3030",
                    )),
                }
                CodeBlock {
                    label: "src/host.rs (Rust Bevy ECS Host · JSON surface)".to_string(),
                    lang: "rust".to_string(),
                    code: JS_QS_HOST.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
                CodeBlock {
                    label: "src/App.tsx (@vmux/sdk/react)".to_string(),
                    lang: "tsx".to_string(),
                    code: JS_QS_UI.to_string(),
                    toast: t("toast-code-copied").to_string(),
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
            div { class: if current == 0 { "block" } else { "hidden" },
                CodeBlock {
                    label: "src/todo/view.rs (Binary rkyv wire)".to_string(),
                    lang: "rust".to_string(),
                    code: HOST_UI_DIOXUS.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
            div { class: if current == 1 { "block" } else { "hidden" },
                CodeBlock {
                    label: "src/TodoPage.tsx (JSON wire · UiSurface::new(...).json())".to_string(),
                    lang: "tsx".to_string(),
                    code: HOST_UI_REACT.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
            div { class: if current == 2 { "block" } else { "hidden" },
                CodeBlock {
                    label: "packages/vmux-js/examples/todo/app.js (Zero-dependency JS)".to_string(),
                    lang: "js".to_string(),
                    code: HOST_UI_VANILLA.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
        }
    }
}
