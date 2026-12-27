# `vmux_deeplink`

Declarative custom URL schemes, file associations, single-instance deep-link handoff, and OS packaging manifest builders for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- Pure Data-Oriented ECS declarations (`UrlScheme`, `FileAssociation`) that any plugin can spawn independently on entities
- RFC 3986 scheme validation and normalization via `TryFrom`
- Typed Bevy `Message` ingestion and routing (`ArgvReceived` -> `DeepLinkReceived` -> `DeepLinkOpened` / `DeepLinkRejected`) ordered via `DeepLinkSet::Ingest` -> `DeepLinkSet::Route`
- Platform-composed Bevy ECS argv plugin (`DeepLinkPlugin { read_startup_argv: true }`) isolating macOS, Linux, and Windows CLI argv parsing
- Wake-driven external OS callback and single-instance IPC handoff via `vmux_channel` (`MessageSender<DeepLinkReceived>` and per-entity `AsyncChannel<DeepLinkReceived>`)
- Deterministic zero-I/O manifest fragment builders for macOS `Info.plist` (`MacosPlistEntry`), Linux XDG `.desktop` (`LinuxDesktopMimeTypes`), and Windows Registry (`WindowsRegistryManifest`)

## License

Dual-licensed under `MIT OR Apache-2.0`.
