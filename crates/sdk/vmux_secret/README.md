# `vmux_secret`

Pure Data-Oriented Bevy ECS plugin for cross-platform OS keychain storage and deterministic in-memory secret stores.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Features

- Entity-scoped secret stores (`Backend`, `BackendKind`, `DefaultStore`, `MemoryEntries`) allowing multiple isolated stores to coexist in one Bevy `World`.
- Redacted, zeroizing `Value` wrapper (`Drop` zeroization via `zeroize`, `Debug` always formats as `Value([REDACTED])`, never implements `Display` or `Serialize`).
- Validated `Key` (`TryFrom` rejecting empty or control-character service/account names).
- Non-blocking native OS keychain I/O offloaded via `vmux_ecs::IoTask` and pure Bevy ECS `PlatformSecretPlugin` (`Security.framework` on macOS, `secret-tool` / Freedesktop Secret Service on Linux, Win32 `advapi32` Credential Manager on Windows, clean fallback elsewhere).
- Deterministic `SecretPlugin::memory()` mode for CI and unit tests without touching the host OS keychain or using locks.
- Typed request and outcome messages (`SetRequest`, `GetRequest`, `DeleteRequest`, `Stored`, `Loaded`, `Deleted`, `Failed`) plus `ChildOf(store)` `Operation` entities with sparse-set `Outcome` components.

## License

Dual-licensed under `MIT OR Apache-2.0`.
