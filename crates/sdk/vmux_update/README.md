# `vmux_update`

Pure Data-Oriented Bevy ECS plugin for signed-manifest application auto-updates.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- Transport-agnostic manifest ingress (`UpdateManifestReceived`) compatible with HTTP polling, local file feeds, or deterministic ECS tests
- Strict `semver::Version` comparison with automatic downgrade and malformed version rejection
- Release channel filtering (`Stable`, `Beta`, `Canary`, `Custom`) and `<os>-<arch>` artifact target matching
- Mandatory `https://` URL enforcement for update endpoints and artifact downloads
- Constant-time lowercase hex SHA-256 verification paired with real Minisign cryptographic signature verification (`minisign-verify`)

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
