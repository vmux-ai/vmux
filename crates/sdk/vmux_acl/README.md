# `vmux_acl`

Declarative per-window and per-origin capability ACL Bevy ECS plugin for scoping IPC events, filesystem roots, shell operations, and network origins.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- Pure message/system-driven default-deny evaluation across canonical `CapabilityGrant` entities (`CheckIpcAccess`, `CheckFsReadAccess`, `CheckFsWriteAccess`, `CheckShellOpenAccess`, `CheckShellRevealAccess`, `CheckShellTrashAccess`, `CheckNetworkAccess` -> `AclEvaluated` + automatic `AclAuditEvent` message & observer trigger)
- Explicit deny rules always override allow rules across all matching grants
- Lexical path traversal (`..`) rejection and component-wise root containment
- Live capability registration (`RegisterCapabilityRequest`) and revocation (`RevokeCapabilityRequest`)
- Serializable policy types for declarative RON/JSON capability manifests

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
