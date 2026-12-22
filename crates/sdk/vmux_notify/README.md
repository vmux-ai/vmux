# `vmux_notify`

Pure Data-Oriented Bevy ECS plugin for native OS desktop notifications.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Features

- Entity-backed active notifications (`NotificationId`, `ActiveNotification`, `NotificationUrgency`) with permission gating (`NotificationPermission`, `NotificationPermissionState`).
- Typed request and lifecycle messages/events (`ShowNotificationRequest`, `DismissNotificationRequest`, `NotificationDelivered`, `NotificationClicked`, `NotificationDismissed`, `NotificationFailed`).
- Non-blocking native OS delivery via `vmux_job::Job` (`osascript` argv-isolated notifications on macOS, `notify-send` with `--` argv separation on Linux, WinRT toast XML on Windows, and clean fallback on other targets).
- Deterministic headless `NotificationBackend::DryRun` + `NotificationDryRunLog` resource for automated ECS testing without touching the OS.

## License

Dual-licensed under `MIT OR Apache-2.0`.
