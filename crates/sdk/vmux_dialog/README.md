# `vmux_dialog`

Pure Data-Oriented Bevy ECS plugin for native OS file/folder open/save pickers and alert/confirm dialogs.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Features

- Entity-backed dialog operations (`DialogId`, `DialogOperation`, `DialogPhase`) with explicit lifecycle and cancellation.
- Typed request and completion messages (`OpenFileDialogRequest`, `SaveFileDialogRequest`, `AlertDialogRequest`, `CancelDialogRequest`, `FileDialogCompleted`, `AlertDialogCompleted`).
- Native macOS AppKit implementation (`NSOpenPanel`, `NSSavePanel`, `NSAlert`) and clean non-macOS fallback.
- Deterministic headless `DialogBackend::Test` + `DialogTestBackend` resource for automated ECS testing without opening OS windows.

## License

Dual-licensed under `MIT OR Apache-2.0`.
