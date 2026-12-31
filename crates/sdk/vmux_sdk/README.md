# `vmux_sdk`

Publishable pure-Rust Bevy ECS + Dioxus + Wry application framework facade for desktop, mobile, web, TUI, CLI, and server applications (`MIT OR Apache-2.0`, zero Chromium dependencies).

`vmux_sdk` re-exports Vmux's pure Data-Oriented ECS primitives, plugin groups, and core framework crates behind lean Cargo feature flags, using `bevy_app` and `bevy_ecs` directly without pulling in Bevy's rendering or game engine crates.

## Quickstart

```rust
use vmux_sdk::prelude::*;

fn main() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(Startup, setup);
    app.update();
}

fn setup(_commands: Commands) {}
```

Enable a target preset such as `desktop`, `web`, `mobile`, `tui`, or `server` (or opt into core modules like `db`, `os`, `secret`, `deeplink`, `test`):

```toml
[dependencies]
vmux_sdk = { version = "0.0.35", features = ["desktop", "db", "secret"] }
```

## Cargo Features

| Feature | Default | Enables |
| --- | --- | --- |
| `ecs` | Yes | Core ECS runtime (`vmux_ecs`, `vmux_time`) |
| `desktop` | No | Native window, Dioxus UI, native menus/dialogs/displays/hotkeys/tray, `query`, `store`, clipboard, file watch |
| `web` | No | `http`, `ui`, runner, and Dioxus SSR (`WebPlugin`) |
| `mobile` | No | `ecs`, `page`, `ui`, and `vmux_page` mobile support |
| `tui` | No | `ecs`, runner, and `vmux_ui::tui` |
| `server` | No | `http`, `transport`, `store`, `jobs`, and headless Tokio runner |
| `ui` / `page` / `window` | No | Dioxus UI, page hosting, and windowing/menus |
| `http` / `transport` | No | HTTP server + Web UI bridge (`WebPlugin`) and authenticated QUIC transport/server |
| `store` / `jobs` / `query` / `db` | No | Schema persistence, blocking job pools, SWR query cache, and async SQLite |
| `os` / `secret` / `deeplink` / `test` | No | OS runtime primitives, OS keychain secrets, URL/file deep links, and `vmux_test` harness |

Standalone ecosystem crates (`vmux_git`, `vmux_lsp`, `vmux_markdown`, `vmux_syntax`, `vmux_diff`, `vmux_flag`, `vmux_capture`, `vmux_inspect`, `vmux_workflow`, `vmux_flex`, `vmux_layout`, `vmux_input`, `vmux_shortcut`, `vmux_setting`, `vmux_path`, `vmux_profile`, `vmux_project`, `vmux_manifest`, `vmux_api`, `vmux_dx`) are published independently on crates.io and can be added directly alongside `vmux_sdk`.

## Core ECS Surface

- **Plugin groups**: `MinimalPlugins` (`ecs`), `DefaultPlugins` and `WindowPlugins` (`window`), `MobilePlugins` (`mobile`), `ServerPlugins` (`http` or `transport`).
- **Host plugins**: `DesktopPlugin` + `DesktopConfig` (`window`), `WebPlugin` + `WebConfig` (`http` / `web`), `WebSessionPlugin` (`http`).
- **Re-exported modules**: `prelude`, `bevy::{app, ecs}`, `ecs`, `time`, `channel`, `task`, and feature-gated submodules (`ui`, `widgets`, `page`, `window`, `menu`, `http`, `transport`, `quic`, `runner`, `store`, `job`, `query`, `db`, `os`, `secret`, `deeplink`, `test`).

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Quickstart](https://vmux.ai/docs/framework-quickstart) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-quickstart.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
