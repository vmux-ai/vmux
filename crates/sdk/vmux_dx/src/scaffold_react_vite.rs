use std::path::PathBuf;

use crate::scaffold::ScaffoldFile;

pub(crate) const REACT_VITE_MAIN: &str = r#"use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use vmux_sdk::prelude::*;

fn main() {
    let addr: SocketAddr = "127.0.0.1:3030".parse().unwrap();
    App::new()
        .add_plugins((
            ServerPlugins,
            UiPlugin::<CounterUiState, IncrementEvent>::default(),
            UiHttpBridgePlugin,
            HostPlugin { addr },
        ))
        .run();
}

struct HostPlugin {
    addr: SocketAddr,
}

impl Plugin for HostPlugin {
    fn build(&self, app: &mut App) {
        let addr = self.addr;
        app.insert_resource(Counter(0))
            .add_systems(Startup, move |mut commands: Commands| {
                let page = commands
                    .spawn(
                        UiSurface::new(
                            "http://127.0.0.1:3030/",
                            "__NAME__",
                            &[CounterUiState::PERMISSION, IncrementEvent::PERMISSION],
                        )
                        .json(),
                    )
                    .id();
                let mut bridge = UiHttpBridgeOps::new(page, "http://127.0.0.1:3030/");
                if let Ok(custom) = std::env::var("VMUX_BRIDGE_TOKEN")
                    && !custom.is_empty()
                {
                    bridge.token = custom;
                }
                bridge.allowed_origins.push("http://127.0.0.1:5173".into());
                bridge.allowed_origins.push("http://localhost:5173".into());
                let token = bridge.token.clone();
                commands.spawn((HttpServer::bind(addr), bridge, UiHttpOutbox::default()));
                println!(
                    "__NAME__ Rust ECS host listening on http://{addr} (open http://127.0.0.1:5173/?token={token})"
                );
            })
            .add_observer(on_ready)
            .add_observer(on_increment);
    }
}

#[derive(Resource)]
struct Counter(i64);

fn on_ready(
    trigger: On<Add<UiIpcReady>>,
    counter: Res<Counter>,
    mut writer: UiStateWriter<CounterUiState>,
) {
    writer.push(trigger.event_target(), CounterUiState { count: counter.0 });
}

fn on_increment(
    trigger: On<UiEvent<IncrementEvent>>,
    mut counter: ResMut<Counter>,
    surfaces: Query<Entity, With<UiIpcReady>>,
    mut writer: UiStateWriter<CounterUiState>,
) {
    counter.0 += trigger.event().delta;
    for surface in &surfaces {
        writer.push(surface, CounterUiState { count: counter.0 });
    }
}

#[ui_state(Default, Eq)]
struct CounterUiState {
    count: i64,
}

#[ui_event(Eq)]
struct IncrementEvent {
    delta: i64,
}
"#;

const REACT_VITE_PACKAGE_JSON: &str = r#"{
  "name": "__NAME__-web",
  "private": true,
  "version": "0.1.0",
  "type": "module",
  "scripts": {
    "dev": "vite",
    "build": "vite build",
    "preview": "vite preview",
    "codegen": "vmux dx codegen --from-rust ../src --out src/contracts.ts",
    "codegen:watch": "vmux dx codegen --from-rust ../src --out src/contracts.ts --watch"
  },
  "dependencies": {
    "@vmux/sdk": "^__VERSION__",
    "react": "^19.0.0",
    "react-dom": "^19.0.0"
  },
  "devDependencies": {
    "@types/react": "^19.0.0",
    "@types/react-dom": "^19.0.0",
    "@vitejs/plugin-react": "^4.3.0",
    "typescript": "^5.7.0",
    "vite": "^6.0.0"
  }
}
"#;

const REACT_VITE_INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>__NAME__</title>
  </head>
  <body>
    <div id="root"></div>
    <script type="module" src="/src/main.tsx"></script>
  </body>
</html>
"#;

const REACT_VITE_CONFIG: &str = r#"import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  server: {
    host: "127.0.0.1",
    port: 5173,
    proxy: {
      "/__vmux": "http://127.0.0.1:3030",
    },
  },
});
"#;

const REACT_VITE_TSCONFIG: &str = r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "jsx": "react-jsx",
    "strict": true,
    "noEmit": true
  },
  "include": ["src"]
}
"#;

const REACT_VITE_MAIN_TSX: &str = r#"import { createRoot } from "react-dom/client";
import { createVmuxClient } from "@vmux/sdk";
import { VmuxProvider } from "@vmux/sdk/react";
import { App } from "./App";

const env = (import.meta as { env?: Record<string, string | undefined> }).env;
const token =
  new URLSearchParams(window.location.search).get("token") ??
  env?.VITE_VMUX_TOKEN;
const client = createVmuxClient({ token, waitMs: 15000 });

createRoot(document.getElementById("root")!).render(
  <VmuxProvider client={client}>
    <App />
  </VmuxProvider>,
);
"#;

const REACT_VITE_APP_TSX: &str = r#"import { defineUiEvent, defineUiState } from "@vmux/sdk";
import { useSendUiEvent, useUiState } from "@vmux/sdk/react";

const CounterUiState = defineUiState<{ count: number }>({
  id: "counter_ui_state@1",
  initial: { count: 0 },
});

const IncrementEvent = defineUiEvent<{ delta: number }>({
  id: "increment@1",
});

export function App() {
  const state = useUiState(CounterUiState);
  const increment = useSendUiEvent(IncrementEvent);

  return (
    <main style={{ fontFamily: "system-ui", padding: 32 }}>
      <h1>__NAME__</h1>
      <p>Canonical Rust ECS count: {state.count}</p>
      <button type="button" onClick={() => void increment({ delta: 1 })}>
        +1
      </button>
    </main>
  );
}
"#;

pub(crate) struct ReactViteTemplate<'a> {
    pub(crate) name: &'a str,
    pub(crate) version: &'a str,
}

impl ReactViteTemplate<'_> {
    pub(crate) fn extra_files(&self) -> Vec<ScaffoldFile> {
        vec![
            ScaffoldFile {
                relative: PathBuf::from("web/package.json"),
                contents: REACT_VITE_PACKAGE_JSON
                    .replace("__NAME__", self.name)
                    .replace("__VERSION__", self.version),
            },
            ScaffoldFile {
                relative: PathBuf::from("web/index.html"),
                contents: REACT_VITE_INDEX_HTML.replace("__NAME__", self.name),
            },
            ScaffoldFile {
                relative: PathBuf::from("web/vite.config.ts"),
                contents: REACT_VITE_CONFIG.into(),
            },
            ScaffoldFile {
                relative: PathBuf::from("web/tsconfig.json"),
                contents: REACT_VITE_TSCONFIG.into(),
            },
            ScaffoldFile {
                relative: PathBuf::from("web/src/main.tsx"),
                contents: REACT_VITE_MAIN_TSX.into(),
            },
            ScaffoldFile {
                relative: PathBuf::from("web/src/App.tsx"),
                contents: REACT_VITE_APP_TSX.replace("__NAME__", self.name),
            },
        ]
    }
}
