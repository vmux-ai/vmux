# Vmux Framework

**Rust made easy**—through ECS composition, clear conventions, and typed macros. Build cross-platform desktop, mobile, web, TUI, and server applications from typed Bevy ECS feature plugins and Dioxus pages.

Start with the [Framework quickstart](framework/framework-quickstart.md) to run a CEF-free native desktop window app or a headless ECS example in minutes. To modify Vmux itself or build a personal fork, see [Make a change](feature-development.md) and [Keep your own version](customization.md).

```mermaid
flowchart TD
    sdk["SDK: crates/sdk/* (MIT / Apache-2.0)"] --> custom["Standalone Rust Apps (Desktop / Web / TUI / Mobile / Service)"]
    sdk --> product["Feature and Product: crates/product/feature/* and crates/product/* (GPL-3.0)"]
    product --> apps["Vmux Apps: crates/product/app/* (Desktop, CLI, Mobile)"]
```

## Guide map

- [Framework quickstart](framework/framework-quickstart.md): scaffold with `vmux new` (`desktop`, `web`, `tui`, `mobile`, `service`, `react-vite`) / `vmux serve` / `vmux bundle`, or run a native window or headless ECS app.
- [Framework examples](framework/framework-examples.md): complete catalog of runnable Desktop, Web, TUI, Mobile, Service, feature, and primitive examples.
- [Core concepts](framework/framework-core-concepts.md): the eight primitives, entity vocabulary, operation policies, async tasks, channels, timers, `vmux_query` SWR cache & `QuerySubscription<Q>`, canonical UI state plugins (`ToastPlugin`, `TabsPlugin`, `TreePlugin`, `SplitPlugin`, `KanbanPlugin`, `PalettePlugin`, `FormPlugin`), and autosave stores.
- [Windows, pages, and menus](framework/framework-windows-and-pages.md): `DesktopPlugin`, `PageHostPlugin`, `UiPlugin`, dumb `vmux_ui` / `@vmux/sdk` clients, declarative menus, and `FeatureHostPlugin`.
- [Testing and plugin authoring](framework/framework-testing-and-plugins.md): deterministic headless testing (`vmux_test`), `vmux.ron` composition, `vmux dx codegen` (Rust -> TypeScript `@vmux/sdk` contracts), `vmux dx bump-version`, capabilities, and isolated product namespaces.
- [Crates and macros reference](framework/framework-reference.md): feature matrix, attribute macro cheat sheet, licensing, and target support matrix.

## Run the examples

Browse the [Framework examples catalog](framework/framework-examples.md) or run them directly with the CLI:

```sh
vmux example --list
vmux example desktop_counter
vmux example web
vmux example tui
vmux example mobile
vmux example service
```

Pass `--headless` (or `VMUX_EXAMPLE_HEADLESS=1`) to smoke-test interactive client examples without opening a window or staying attached to a terminal/socket.

## Validate external SDK consumers

Independent Cargo workspace compatibility suites live in `tests/sdk/core` and `tests/sdk/host`:

```sh
vmux dx test sdk
vmux dx test sdk --host
vmux dx test sdk --git
vmux dx test sdk --publish
```

Neither command launches Vmux. `--git` copies the consumer workspace and verifies pinned immutable Git revisions and dependency isolation without private cloud crates or `bevy_cef`. `--publish` verifies publishable SDK manifests, `MIT OR Apache-2.0` licensing across the dependency closure, topological crate ordering, and `cargo package --locked --no-verify` across all publishable SDK crates under `crates/sdk/*`.

## Pin a compatible SDK

Use `vmux_sdk` for external pure-Rust applications that want the publishable `MIT OR Apache-2.0` facade without Vmux product features (`crates/product/feature/*`) or Chromium (`bevy_cef`). `vmux_app` remains the monorepo product composition crate (`GPL-3.0-or-later`).

During `0.0.x` and `0.1.x`, keep every `vmux_*` dependency on the exact same release version (or exact reviewed `main` commit before crates.io publication). Mixing revisions can produce incompatible ECS types even when their names match. The supported Bevy minor is `0.20`; any Bevy minor upgrade bumps the SDK minor version (`0.x`). Breaking changes may occur between `0.1.x` minor releases until `1.0.0`, while patch releases (`0.1.y`) preserve API compatibility within the same Bevy minor.

Root `[patch.crates-io]` overrides (`bevy_window-0.20.1`) and vendored CEF runtime crates (`vmux_cef`) are workspace-only concerns for the Vmux desktop product: CEF is isolated to `vmux_browser` / `vmux_ecs/cef`, and external SDK consumers compile directly against upstream crates.io releases of `bevy_window` and `bevy_world_serialization`. See [Dependencies and vendored patches](dependencies.md) for the full patch inventory and upgrade checklist.

Store schemas belong to their features. Keep reflected names stable, version persisted contracts, and provide a migration or explicit refusal before accepting incompatible data.
