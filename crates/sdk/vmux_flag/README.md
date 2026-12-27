# `vmux_flag`

Pure Data-Oriented Bevy ECS feature flag and experiment evaluation runtime with deterministic precedence (`Env > Local > Cloud > Default`), attribute targeting, SHA-256 percentage rollouts, sticky assignments, durable caching, HTTP snapshot polling, and prerequisite DAG cycle protection.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`).

## Quickstart

```rust
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageWriter};
use vmux_flag::{
    FlagDefinition, FlagKey, FlagKind, FlagPlugin, FlagSet, FlagValue, Flags,
    RegisterFlagRequest,
};

fn main() {
    let mut app = App::new();
    app.add_plugins(FlagPlugin)
        .add_systems(Startup, register_flags)
        .add_systems(Update, check_flag.after(FlagSet::Evaluate));
    app.update();
}

fn register_flags(mut register: MessageWriter<RegisterFlagRequest>) {
    register.write(RegisterFlagRequest::from(FlagDefinition {
        key: FlagKey::from("editor.inline_diff"),
        kind: FlagKind::Release,
        default: FlagValue::Bool(false),
        owner: "editor".into(),
        description: "Enable inline diff rendering".into(),
        requires: Vec::new(),
    }));
}

fn check_flag(flags: Flags) {
    let _enabled = flags.enabled("editor.inline_diff");
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `ecs` | Yes | Registers `FlagPlugin`, `RuntimePlugin`, `Flags`, and Bevy ECS components/messages |
| `sync` | Yes | Persists and file-watches local overrides (`FlagOverrideSyncPlugin`, `FlagOverrideStore`) |
| `manifest-gate` | No | Gates feature manifests on flag state (`ManifestFlagGatePlugin`) |
| `profile` | No | Integrates profile-scoped override paths via `vmux_profile` |
| `cache` | No | Durable retention cache, sticky `experiment` assignments, and `inspection` snapshots |
| `http` | No | Authenticated HTTP cloud snapshot polling (`http` module) |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `flag` feature flag (`vmux_sdk::flag`).

## Core ECS Surface

- **Plugins**: `FlagPlugin`, `RuntimePlugin`, `FlagOverrideSyncPlugin` (`sync`), `ManifestFlagGatePlugin` (`manifest-gate`).
- **System sets**: `FlagSet::{Register, Evaluate, Notify}`, `Set::{Clock, Prepare, Accept, Evaluate, Retain, Publish}`, `FlagOverrideSyncSet` (`sync`), `ManifestFlagGateSet` (`manifest-gate`).
- **SystemParam**: `Flags` (`enabled`, `value`, `source`, `variant`, `definition`, `state`, `when_enabled`).
- **Components & resources**: `FlagIndex`, `FlagDefinition`, `FlagState`, `FlagContext`, `FlagEnvOverrides`, `FlagLocalOverrides`, `FlagCloudSnapshot`, `Provider`, `ReleaseProvider`, `Now`, `OverridePolicy`.
- **Messages & events**: `RegisterFlagRequest`, `SetLocalFlagOverrideRequest`, `ClearLocalFlagOverrideRequest`, `ApplyFlagSnapshotRequest`, `RecordFlagExposureRequest`, `FlagChanged`, `FlagExposure`, `FlagOverrideFailed`.
- **Rules**: `TargetingRule`, `RolloutRule`, `AttributeCondition`, `MatchOperator`, `CloudFlagRule`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
