# `vmux_sdk`

Composable pure-Rust Bevy ECS + Dioxus + Wry application framework facade for desktop, headless, CLI, daemon, and server applications.

`vmux_sdk` re-exports the publishable `MIT OR Apache-2.0` Vmux framework crates behind granular Cargo features with zero Vmux product features or Chromium (`bevy_cef`) dependencies.

## Features

- `ecs` (default): `vmux_ecs`, `vmux_time`, `vmux_channel`, `vmux_task`, and `MinimalPlugins`
- `contracts`: typed `#[ui_state]`, `#[ui_event]`, and `#[host_event]` contracts (`vmux_api`)
- `ui`: lean Dioxus component kit, Fluent i18n, and theme hooks (`vmux_ui`)
- `page`, `page-host`, `page-host-native`, `page-hot-reload`: CEF-free Dioxus + Wry page hosting (`vmux_page`)
- `window`, `window-native`: reactive desktop window host shell (`vmux_window`) and `DefaultPlugins`
- `runner`, `http-server`, `quic-server`: wake-driven Tokio runner and ECS-native HTTP/QUIC servers (`ServerPlugins`)
- `store`, `watch`, `jobs`, `flex`, `menu`, `menu-native`, `lsp`, `test-harness`, `host`, `markdown`, `syntax`, `clipboard`, `path`, `spawn`, `transport`

## Compatibility & Versioning

During `0.0.x` and `0.1.x`, keep all `vmux_*` crates on the same release version. The supported Bevy minor is `0.19`.

## License

Dual-licensed under `MIT OR Apache-2.0`.
