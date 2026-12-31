# `vmux_input`

Cross-platform native keyboard, pointer, and wheel input routing, chord/keymap resolution, and platform input environment detection for Bevy ECS.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.
For most external applications, depend on the [`vmux_sdk`](https://crates.io/crates/vmux_sdk) facade crate and enable the corresponding feature flag.

## Cargo features

- `host` (default): enables the Bevy ECS `InputPlugin`, native keyboard/pointer/wheel pipelines, keymap chord routing, and platform adapters (macOS AppKit, Linux X11/Wayland, Windows Win32, and fallback).
- `--no-default-features`: compiles headlessly with zero runtime dependencies.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
