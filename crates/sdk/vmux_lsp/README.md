# `vmux_lsp`

Renderer-independent Bevy ECS language server ownership, document synchronization, diagnostics, and request lifecycles.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). `vmux_lsp` models workspace roots, language servers, open documents, and stamped in-flight requests as canonical ECS entities and relationships so stale replies from superseded document versions or restarted servers are discarded automatically.

## Quickstart

```rust
use std::path::PathBuf;
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::{ChildOf, Commands, IntoScheduleConfigs, MessageReader};
use vmux_lsp::{
    LaunchServer, LspPlugin, Root, Server, ServerKey, Set, StartServer,
};

fn main() {
    let mut app = App::new();
    app.add_plugins(LspPlugin)
        .add_systems(Startup, spawn_server)
        .add_systems(Update, handle_launches.after(Set::Servers));
    app.update();
}

fn spawn_server(mut commands: Commands) {
    let root_path = PathBuf::from("/workspace/project");
    let root = commands.spawn(Root).id();
    commands.spawn((
        ChildOf(root),
        Server,
        ServerKey {
            root: root_path.into(),
            command: "rust-analyzer".into(),
            ..Default::default()
        },
        StartServer,
    ));
}

fn handle_launches(mut launches: MessageReader<LaunchServer>) {
    for launch in launches.read() {
        let _ = (launch.server, &launch.key.command);
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `runtime` | No | Enables `LspRuntimePlugin`, process spawning, tool/artifact installers, catalog registry, and `EnvConfig` |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `lsp` feature flag (`vmux_sdk::lsp`).

## Core ECS Surface

- **Plugins**: `LspPlugin`, `LspRuntimePlugin` (`runtime`).
- **System sets**: `Set::{Servers, Documents, Diagnostics, Requests}`.
- **Components & relationships**: `Root`, `Server`, `ServerKey`, `StartServer`, `Stopped`, `ServerFailure`, `ServerCompleted`, `ServerBinding` / `ServerUsers`, `Document`, `DocumentPath`, `DocumentBinding` / `DocumentViews`, `Stamp`, `Transport`, `Capabilities`, `Diagnostics`, `DiagnosticPath`, `PendingCall`, `RequestPolicy`.
- **Messages**: `LaunchServer`, `RestartServer`, `StopServer`, `OpenDocument`, `ChangeDocument`, `CloseDocument`, `DocumentApplied`, `DocumentFailure`, `ReceivedDiagnostics`.
- **SystemParam & protocol modules**: `Lookup` (`server`, `document`, `diagnostics`, `request`, `stamp_current`), `lsp_types`, `framing`, `wire`, `uri`, `semantic`, `workspace_edit`, `registry`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
