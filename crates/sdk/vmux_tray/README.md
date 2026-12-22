# `vmux_tray`

Pure Data-Oriented Bevy ECS plugin for OS system tray and menu-bar status icons.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Features

- Entity-backed tray icons (`TrayId`, `TrayIcon`, `TrayMenuItemId`, `TrayMenuItemKind`) with RAII `TrayHandleGuard` cleanup on entity despawn.
- Concrete typed lifecycle and click messages/events (`CreateTrayRequest`, `UpdateTrayRequest`, `RemoveTrayRequest`, `TrayIconClicked`, `TrayMenuItemClicked`, `InjectTrayIconClick`, `InjectTrayMenuClick`).
- Native macOS AppKit `NSStatusBar` / `NSStatusItem` / `NSMenu` implementation and clean cross-platform fallback.
- Deterministic `TrayBackend::Headless` + `TrayRecordedActions` resource for automated ECS testing without touching OS status bars.

## License

Dual-licensed under `MIT OR Apache-2.0`.
