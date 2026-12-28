# Crates and macros reference

## Public namespaces and Cargo features

Enable capabilities on `vmux_sdk` (`MIT OR Apache-2.0`) for standalone external applications, or on `vmux_app` (`GPL-3.0-or-later`) when composing Vmux product features:

| Crate | Cargo feature | Available behavior |
|---|---|---|
| `vmux_sdk` / `vmux_app` | `ecs` (default on `vmux_sdk`) | Re-exported Bevy `0.20`, core entity vocabulary, scoped identity, `ScheduleExecutorPlugin` (single-threaded main schedules by default; opt out via `.set(ScheduleExecutorPlugin::multi_threaded())` or `.build().disable::<ScheduleExecutorPlugin>()`), `OperationPlugin`, leases, generations, dirty/selection, canonical UI state plugins (`ToastPlugin`, `TabsPlugin`, `TreePlugin`, `SplitPlugin`, `KanbanPlugin`, `PalettePlugin`, `FormPlugin`), `ShutdownPlugin`, `TaskPlugin`/`IoTaskPlugin`, `channel`, `time`, and `MinimalPlugins`. |
| `vmux_sdk` / `vmux_app` | `contracts` | Shared typed contracts (`UiState`, `UiEvent`, `HostEvent`, `UiEventPermissions`, `UiStateFrame`, `PageReady`). |
| `vmux_sdk` / `vmux_app` | `ui` | `vmux_ui` component kit (`features = ["dioxus"]`: `VirtualList`, `Pagination`, `InfiniteSentinel`, `DataTable`, `LogViewer`, `MarkdownView`, `DiffViewer`, `ToastStack`, `KanbanBoard`, `CommandPalette`, `TreeView`, `DropIndicator`, `SplitPane`, `Tabs`, `PropertyGrid`, `Timeline`, `format`), theme, Fluent i18n, `use_ui_state`, and `send` / `send_ui_event`. |
| `vmux_sdk` / `vmux_app` | `page`, `page-host`, `page-host-native`, `page-hot-reload` | `Page`, `PagePlugin`, `#[page]`, plus CEF-free Wry + Dioxus `PageHostPlugin`, `HostedPage`, `PageRoot`, `PageStylesheet`, `PageBounds`, `PageAppearance`, and `PageScriptRequest`. |
| `vmux_sdk` / `vmux_app` | `window`, `window-native` | Reactive `DesktopPlugin`, `DesktopConfig`, `DisplayRelocationPlugin`, and `DefaultPlugins`. |
| `vmux_sdk` / `vmux_app` | `watch`, `jobs`, `query`, `store` | `FileWatchPlugin`, bounded multi-lane `JobsPlugin` / `JobPlugin`, headless SWR/pagination/mutation `QueryCachePlugin<K, V>` / `QueryPlugin` / `QuerySubscription<Q>` / `InfiniteQueryPlugin` / `MutationPlugin` (`vmux_query`), declarative `#[store]` schemas, and `AutoSavePlugin`. |
| `vmux_sdk` / `vmux_app` | `runner`, `http-server`, `ui-bridge`, `web`, `quic-server` | Wake-driven `HeadlessTokioRunner`, `WinitWakePlugin`, `ServerPlugins`, `HttpServerPlugin`, JSON `WebPlugin` for `@vmux/sdk` JS/React clients, Dioxus SSR `WebPlugin`, and `QuicServerPlugin`. |
| `vmux_sdk` / `vmux_app` | `menu`, `menu-native`, `flex`, `lsp`, `host` | Declarative OS menus, flexbox layout, LSP lifecycles (app-supplied transport), and isolated `ProfilePaths` / `ServicePaths`. |
| `vmux_sdk` | `window-notify`, `window-diagnostics`, `window-shutdown-signal`, `window-macos-glass`, `window-relaunch`, `update`, `capture`, `capture-screenshots`, `capture-recording`, `tray`, `nav`, `widgets` | OS notifications, rolling file/crash diagnostics (`DiagnosticsPlugin` / `DiagnosticsConfig`, included in `DefaultPlugins` under `window-diagnostics`), Unix shutdown signals, macOS Liquid Glass / splash, self-relaunch, auto-updater (`vmux_window::update`), and system tray (`vmux_window::tray`) drivers, native window screenshots & recording (`vmux_capture`), and canonical Dioxus-free ECS widget & mobile navigation state machines (`vmux_ui` with `default-features = false`: `vmux_ui::widgets`, `vmux_ui::nav`). |
| `vmux_sdk` | `os`, `artifact`, `artifact-jobs`, `feature`, `project`, `project-filesystem`, `tui`, `git`, `test-harness`, `markdown`, `syntax`, `diff`, `clipboard`, `path`, `transport` | Consolidated OS runtime (`vmux_os`: power, notifications, autostart, shell, crash, update, ACL, and verified HTTPS artifact downloads/extraction), feature manifest composition (`vmux_feature`), project registration (`vmux_project`), Dioxus TUI DOM (`vmux_ui::tui`), headless Git core (`vmux_git`), headless test harness, syntax highlighting palettes (`vmux_syntax`), line/word/unified diff engine (`vmux_diff`), clipboard (`vmux_ecs::clipboard`), bounded subprocess helpers (`vmux_job::process`), and reusable SDK utilities. |
| `vmux_app` (`GPL-3.0`) | `layout`, `layout-runtime`, `project`, `extension-core`, `extension`, `manifest`, `hosting` | Product workspace layout, project archive runtime, extension catalog, `FeatureManifest` composition, and `FeatureHostPlugin`. |

## Attribute macros cheat sheet

| Macro | Purpose |
|---|---|
| `#[ui_state]` / `#[vmux_api::ui_state]` | Declares a projected `UiState` contract (optionally `patch = MyPatch`) serialized via `rkyv`. Re-exported from `vmux_sdk::prelude` without direct `vmux_api`/`serde`/`rkyv` dependencies. |
| `#[ui_state_patch]` / `#[vmux_api::ui_state_patch]` | Declares a delta patch type applied to a `UiState`. |
| `#[ui_event]` / `#[vmux_api::ui_event]` | Declares a typed intent sent from pages to ECS. |
| `#[host_event]` / `#[vmux_api::host_event]` | Declares a one-way host-to-UI binary event. |
| `#[contract]` / `#[string_id]` | Declares shared `serde` + `rkyv` wire DTOs and transparent string ID newtypes. |
| `#[component(...)]` | Declares Bevy `Component` / `Reflect` types (`vmux_sdk::prelude` / `vmux_ecs`). |
| `#[plugin(...)]` / `#[system_set]` / `#[phantom_default]` | Declares idempotent plugin wiring (`requires`, `jobs`, `messages`, `resources`, `types`, `ui_states`, `ui_events`, `configure`), system sets, and unconstrained `PhantomData` defaults. |
| `#[vmux_page::page(...)]` | Binds a Dioxus `#[component]` and declared state/event contracts to a `Page`. |
| `#[menu(...)]` / `#[vmux_sdk::menu::menu]` | Generates declarative menu bar / submenu / accelerator definitions for `MenuActionPlugin`. |
| `#[store(track; ...)]` / `#[vmux_ecs::store(track; ...)]` | Declares a persisted store schema and change-tracking observers for `AutoSavePlugin`. |
| `#[channels]` / `#[vmux_ecs::channels]` | Eliminates boilerplate when draining multiple `AsyncChannelPlugin` streams. |
| `#[vmux_feature::manifest("vmux.ron")]` | Declares a compiled feature manifest source and registration helpers. |

## Platform support matrix

| Target | Core ECS / Headless / Runner / HTTP / QUIC | Native Desktop Window (`vmux_window` + `vmux_page` + `vmux_menu`) | Product Host |
|---|---|---|---|
| macOS (Apple Silicon) | Verified | Verified (Wry + Dioxus + native AppKit `vmux_menu`, CEF-free) | Verified (`vmux_desktop`) |
| Linux (CI) | Verified | Verified in CI (Wry WebKitGTK + `bevy_winit` + `vmux_menu`, CEF-free) | Headless / CLI / Daemon |
| Windows (CI) | Verified (SDK native stack) | Verified in CI (Wry WebView2 + `bevy_winit` + native Win32 `vmux_menu`, CEF-free) | Unverified |
| iOS | Core verified | `vmux_page` Wry support | Verified (`vmux_mobile`) |
| Android / Web | Unverified | Planned | Unverified |

## Publishable crates, licensing, and publish order

Workspace crates use two license tiers enforced by `vmux dx test sdk --publish` and `deny.toml`:

- **`MIT OR Apache-2.0` (SDK & CEF runtime crates)**: All reusable SDK crates under `crates/sdk/*` (`vmux_macro` through `vmux_sdk`, including `vmux_os`, `vmux_query`, `vmux_capture`, `vmux_feature`, `vmux_inspect`, `vmux_project`, `vmux_dx`, `vmux_git`) plus the unified `vmux_cef` runtime crate. External consumers targeting crates.io should depend on `vmux_sdk` (or individual SDK crates below).
- **`GPL-3.0-or-later` (client applications & product crates)**: `crates/product/app/*` (`vmux_cli`, `vmux_desktop`, `vmux_mobile`, `vmux_tui`), `crates/product/feature/*` (including `vmux_remote` host & client, `vmux_terminal`, `vmux_editor`, `vmux_layout`, `vmux_shortcut`), and `crates/product/*` (`vmux_app`, `vmux_browser`, `vmux_mcp`, `vmux_process`, `vmux_vm`). Available under commercial dual-licensing for enterprise closed-source embedding.
- Brand and distribution identifiers are governed by `TRADEMARK.md`.

Exact topological SDK crates.io publish order (Layer 0–9):

1. **Layer 0**: `vmux_macro`, `vmux_time`, `vmux_task`, `vmux_flex`, `vmux_path`, `vmux_markdown`
2. **Layer 1**: `vmux_api`, `vmux_channel`, `vmux_menu`, `vmux_store`, `vmux_profile`
3. **Layer 2**: `vmux_ecs`
4. **Layer 3**: `vmux_job`, `vmux_os`, `vmux_runner`, `vmux_http`, `vmux_transport`, `vmux_lsp`, `vmux_test`, `vmux_ui`
5. **Layer 4**: `vmux_query`, `vmux_page`
6. **Layer 5**: `vmux_window`, `vmux_capture`
7. **Layer 6**: `vmux_feature`, `vmux_inspect`, `vmux_project`, `vmux_dx`
8. **Layer 7**: `vmux_git`
9. **Layer 8**: `vmux_sdk`

Full workspace publish order (all 32 `crates/sdk/*`, `vmux_cef`, `crates/product/*`, and `crates/product/app/*` — 69 crates total) is defined in `vmux.toml` (`[[publish.crates]]`) and validated by `vmux dx test sdk --publish`.

## DX CLI commands

| Command | Purpose |
| --- | --- |
| `vmux new <name> --template <tpl>` | Scaffold a standalone app (`desktop`, `web`, `tui`, `mobile`, `service`, `react-vite`). |
| `vmux init --js [--dir <dir>]` | Auto-detect `pnpm`/`bun`/`yarn`/`npm` and scripts, wire `@vmux/sdk`, and configure `[targets.frontend]` in `vmux.toml` for single-command `vmux serve` and `vmux bundle`. |
| `vmux dx codegen [--input <json>] [--out <ts>] [--check]` | Generate typed `@vmux/sdk` TypeScript `defineUiState` / `defineUiEvent` contracts from JSON Schema. |
| `vmux dx bump-version <semver> [--dry-run]` | Atomically synchronize `[workspace.package] version`, internal crate pins, and `packages/vmux-js/package.json`. |
| `vmux dx test sdk --publish` | Audit publishable crate manifests, licenses, topological DAG, and packaging. |
