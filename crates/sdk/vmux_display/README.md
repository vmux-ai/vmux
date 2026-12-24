# `vmux_display`

Pure Data-Oriented ECS Bevy plugin for multi-display discovery and hotplug tracking for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- Reconciles display entities (`DisplayId`, `DisplayName`, `DisplayBounds`, `DisplayWorkArea`, `DisplayScaleFactor`, `DisplayRefreshRate`, `PrimaryDisplay`) from a configurable `DisplayBackend` resource (`Native` or `Scripted`).
- Emits concrete lifecycle messages (`DisplayConnected`, `DisplayChanged`, `DisplayDisconnected`) on initial discovery and `RefreshDisplaysRequest`.
- Provides `DisplayQuery` (`QueryData`), `DisplayInfo`, `DisplayPointHit`, and `SortedDisplays` for querying displays across multi-monitor coordinate spaces, including negative coordinates.

## License

Dual-licensed under `MIT OR Apache-2.0`.
