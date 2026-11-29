# Vmux Framework

Build pure-Rust desktop, headless, CLI, daemon, and MCP applications from typed Bevy ECS feature plugins and Dioxus pages.

Start with the [Framework quickstart](framework/framework-quickstart.md) to run a CEF-free native desktop window app or a headless ECS example in minutes. To modify Vmux itself or build a personal fork, see [Make a change](feature-development.md) and [Keep your own version](customization.md).

## Guide map

- [Framework quickstart](framework/framework-quickstart.md): run a native counter window, a split workspace, or a headless ECS app.
- [Core concepts](framework/framework-core-concepts.md): the eight primitives, entity vocabulary, operation policies, async tasks, channels, timers, and autosave stores.
- [Windows, pages, and menus](framework/framework-windows-and-pages.md): `WindowHostPlugin`, `PageHostPlugin`, `UiPlugin`, `vmux_ui`, declarative menus, and `WebHostPlugin`.
- [Testing and plugin authoring](framework/framework-testing-and-plugins.md): deterministic headless testing, `feature.ron` composition, capabilities, and isolated product namespaces.
- [Crates and macros reference](framework/framework-reference.md): complete `vmux_app` feature matrix, attribute macro cheat sheet, and target support matrix.

## Run the examples

Runnable Bevy-style client and primitive examples live in [`examples/`](https://github.com/vmux-ai/vmux/blob/main/examples/README.md):

```sh
cargo run -p vmux_examples --features window --example window_counter
cargo run -p vmux_examples --features web --example client_web
cargo run -p vmux_examples --example client_tui
cargo run -p vmux_examples --features mobile --example client_mobile
cargo run -p vmux_examples --features service --example client_service
```

Pass `VMUX_EXAMPLE_HEADLESS=1` to smoke-test interactive client examples without opening a window or staying attached to a terminal/socket.

## Validate external SDK consumers

Independent Cargo workspace compatibility suites live in `tests/sdk/core` and `tests/sdk/host`:

```sh
vmux dx test sdk
vmux dx test sdk --host
vmux dx test sdk --git
vmux dx test sdk --publish
```

Neither command launches Vmux. `--git` copies the consumer workspace and verifies pinned immutable Git revisions and dependency isolation without private cloud crates or `bevy_cef`. `--publish` verifies publishable SDK manifests, `MIT OR Apache-2.0` licensing across the dependency closure, topological crate ordering, and `cargo package --locked --no-verify` across all 27 publishable crates.

## Pin a compatible SDK

Use `vmux_sdk` for external pure-Rust applications that want the publishable `MIT OR Apache-2.0` facade without Vmux product features (`crates/feature/*`) or Chromium (`bevy_cef`). `vmux_app` remains the monorepo product composition crate (`GPL-3.0-or-later`).

During `0.0.x` and `0.1.x`, keep every `vmux_*` dependency on the exact same release version (or exact reviewed `main` commit before crates.io publication). Mixing revisions can produce incompatible ECS types even when their names match. The supported Bevy minor is `0.19`; any Bevy minor upgrade bumps the SDK minor version (`0.x`). Breaking changes may occur between `0.1.x` minor releases until `1.0.0`, while patch releases (`0.1.y`) preserve API compatibility within the same Bevy minor.

Root `[patch.crates-io]` entries (`bevy_cef*`, `bevy_window-0.19.0`, `bevy_world_serialization-0.19.1`) are workspace-only optimizations for the Vmux desktop product: CEF is isolated to `vmux_browser` / `vmux_ecs/cef`, and external SDK consumers compile directly against upstream crates.io releases of `bevy_window` and `bevy_world_serialization`.

Store schemas belong to their features. Keep reflected names stable, version persisted contracts, and provide a migration or explicit refusal before accepting incompatible data.
