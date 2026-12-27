# `vmux_deeplink`

Declarative custom URL schemes, file associations, single-instance deep-link handoff, and OS packaging manifest builders for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- Pure Data-Oriented ECS declarations (`UrlScheme`, `FileAssociation`) that any plugin can spawn independently on entities
- RFC 3986 scheme validation and normalization via `TryFrom`
- Typed Bevy `Message` routing (`DeepLinkReceived` -> `DeepLinkOpened` / `DeepLinkRejected`)
- Wake-driven external OS callback and single-instance IPC handoff via `vmux_channel` (`MessageSender<DeepLinkReceived>` and per-entity `AsyncChannel<DeepLinkReceived>`)
- Deterministic zero-I/O manifest fragment builders for macOS `Info.plist` (`MacosPlistEntry`), Linux XDG `.desktop` (`LinuxDesktopMimeTypes`), and Windows Registry (`WindowsRegistryManifest`)
- Platform-isolated CLI argv deep-link extraction (`ArgvDeepLinks`)

## License

Dual-licensed under `MIT OR Apache-2.0`.
