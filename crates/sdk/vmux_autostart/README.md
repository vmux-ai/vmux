# `vmux_autostart`

Cross-platform OS login-item autostart registration and single-instance handoff Bevy ECS plugin for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- Pure Data-Oriented ECS contract (`AutostartConfig`, `AutostartStatus`, `AutostartBackend`, `AutostartPlugin`, `AutostartSet`)
- Typed Bevy `Message` requests and notifications (`EnableAutostartRequest`, `DisableAutostartRequest`, `QueryAutostartRequest`, `AutostartChanged`, `SecondInstanceArgsReceived`)
- Cross-platform serialization codecs (`LaunchAgentPlist`, `DesktopEntry`, `WindowsRunEntry`) via `TryFrom<&AutostartConfig>`
- Isolated platform backends for macOS LaunchAgents, Linux XDG autostart `.desktop` entries, Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, plus deterministic directory and in-memory backends for automated ECS testing

## License

Dual-licensed under `MIT OR Apache-2.0`.
