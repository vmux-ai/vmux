# `vmux_secret`

Cross-platform OS keychain storage and deterministic in-memory secret stores for pure Data-Oriented Bevy ECS.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Secret values zeroize on drop via `zeroize` and redact in `Debug` (`Value([REDACTED])`). Native keychain I/O (`Security.framework` on macOS, Secret Service on Linux, Win32 Credential Manager on Windows) runs asynchronously on `vmux_ecs::AsyncIoTask`, while `SecretPlugin::memory()` provides a deterministic store for tests and CI.

## Quickstart

```rust
use bevy_app::App;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::{Entity, With};
use vmux_secret::{
    DefaultStore, GetRequest, Key, Loaded, SecretPlugin, SetRequest, Value,
};

fn main() {
    let mut app = App::new();
    app.add_plugins(SecretPlugin::memory());

    let store = app
        .world_mut()
        .query_filtered::<Entity, With<DefaultStore>>()
        .single(app.world())
        .expect("default secret store");

    let key = Key::try_from(("myapp", "api-token")).expect("valid key");
    app.world_mut().write_message(SetRequest {
        store,
        key: key.clone(),
        value: Value::from("token-value"),
    });
    app.update();

    app.world_mut().write_message(GetRequest { store, key });
    app.update();

    for loaded in app.world_mut().resource_mut::<Messages<Loaded>>().drain() {
        let _ = (loaded.key, loaded.value.is_some());
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with OS keychain backends (platform-selected at compile time) and `SecretPlugin::memory()` enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `secret` feature flag (`vmux_sdk::secret`).

## Core ECS Surface

- **Plugin**: `SecretPlugin` (`SecretPlugin::memory()`, `SecretPlugin::keychain(namespace)`).
- **System sets**: `SecretSet::{Retire, Admit, Collect}`.
- **Components**: `DefaultStore`, `Backend`, `MemoryEntries`, `Operation`, `Outcome`.
- **Request messages**: `SetRequest`, `GetRequest`, `DeleteRequest`.
- **Outcome messages**: `Stored`, `Loaded`, `Deleted`, `Failed`.
- **Value & key types**: `Key` (`TryFrom` validation), `Value` (constant-time `PartialEq`, zeroizing `Drop`, redacted `Debug`), `BackendKind::{OsKeychain, Memory}`, `OperationKind`, `OutcomeKind`, `SecretError`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
