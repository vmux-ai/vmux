# `vmux_sdk`

Publishable pure-Rust Bevy ECS + Dioxus + Wry application framework facade for desktop, mobile, web, TUI, CLI, and server applications (`MIT OR Apache-2.0`, zero Chromium dependencies).

`vmux_sdk` re-exports Vmux's pure Data-Oriented ECS primitives, plugin groups, and optional capability crates behind fine-grained Cargo feature flags, using `bevy_app` and `bevy_ecs` directly without pulling in Bevy's rendering or game engine crates.

## Quickstart

```rust
use bevy_app::{App, Startup};
use bevy_ecs::prelude::Commands;
use vmux_sdk::MinimalPlugins;

fn main() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(Startup, setup);
    app.update();
}

fn setup(_commands: Commands) {}
```

Enable a target preset such as `desktop`, `server`, `web`, `mobile`, or `tui` (or individual domain flags like `db`, `query`, `store`, `flag`, `secret`):

```toml
[dependencies]
vmux_sdk = { version = "0.0.35", features = ["desktop", "db", "secret"] }
```

## Cargo Features

| Feature | Default | Enables |
| --- | --- | --- |
| `ecs` | Yes | Core ECS runtime (`vmux_ecs`, `vmux_time`, `vmux_channel`, `vmux_task`) |
| `desktop` | No | Native window, Dioxus UI, native menus, `query`, `store`, `clipboard`, `watch` |
| `server` | No | `http-server`, `quic-server`, `runner`, `store`, `jobs` |
| `web` | No | `http-server`, `runner`, `ui`, Dioxus SSR (`WebPlugin`) |
| `mobile` / `mobile-native` | No | `ecs`, `page-host`, `ui`, and `vmux_page` mobile support |
| `tui` | No | `ecs`, `runner`, and `vmux_tui_dom` |
| `contracts` / `ui` / `page` / `window` | No | Typed UI contracts (`vmux_api`), Dioxus UI, page host, and windowing |
| `jobs` / `query` / `store` / `db` | No | Bounded worker pools, SWR query cache, schema persistence, and async SQLite |
| `flag` / `secret` / `deeplink` / `inspect` | No | Feature flags, OS keychain secrets, URL/file deep links, and ECS DevTools |
| `lsp` / `diff` / `markdown` / `syntax` | No | Language server lifecycle, diff engine, markdown parser, and syntax themes |
| `path` / `transport` / `quic-server` | No | Scoped path primitives and authenticated QUIC transport/server |
| `test-harness` / `typegen` | No | Deterministic `vmux_test` harness and TypeScript contract generation |

## Core ECS Surface

- **Plugin groups**: `MinimalPlugins` (`ecs`), `DefaultPlugins` and `WindowPlugins` (`window`), `MobilePlugins` (`mobile`), `ServerPlugins` (`http-server` or `quic-server`).
- **Host plugins**: `DesktopPlugin` + `DesktopConfig` (`window`), `WebPlugin` + `WebConfig` (`web` / `ui-bridge`), `WebSessionPlugin` (`ui-bridge`).
- **Re-exported modules**: `prelude`, `bevy::{app, ecs}`, `ecs`, `time`, `channel`, `task`, and feature-gated submodules (`db`, `query`, `store`, `job`, `flag`, `secret`, `deeplink`, `inspect`, `lsp`, `diff`, `markdown`, `syntax`, `path`, `transport`, `quic`, `test`, `ui`, `page`, `window`).

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Quickstart](https://vmux.ai/docs/framework-quickstart) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-quickstart.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
