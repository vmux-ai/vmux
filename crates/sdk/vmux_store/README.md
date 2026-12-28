# `vmux_store`

Schema-driven pure Data-Oriented Bevy ECS persistence, automatic component change tracking, debounced auto-save, and typed RON/JSON document stores.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Built on `bevy_ecs`, `bevy_reflect`, `bevy_world_serialization`, `vmux_time`, and `vmux_path`, `vmux_store` supports both reflected ECS world snapshots (`StorePlugin`) and single-document persistence (`DocumentPlugin`).

## Quickstart

```rust
use std::path::PathBuf;
use bevy_app::{App, Update};
use bevy_ecs::prelude::{Component, MessageReader};
use serde::{Deserialize, Serialize};
use vmux_store::{
    DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentStoreConfig,
};

#[derive(Component, Clone, Default, Serialize, Deserialize)]
struct UserPrefs {
    theme: String,
}

fn main() {
    let config = DocumentStoreConfig::<UserPrefs> {
        path: Some(PathBuf::from("prefs.ron")),
        format: DocumentFormat::Ron,
        ..Default::default()
    };
    let mut app = App::new();
    app.add_plugins(DocumentPlugin::new(config))
        .add_systems(Update, on_loaded);
    app.update();
}

fn on_loaded(mut loaded: MessageReader<DocumentLoaded<UserPrefs>>) {
    for _event in loaded.read() {}
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with `StorePlugin`, `SchemaPlugin`, `AutoSavePlugin`, `DocumentPlugin`, and `#[vmux_store::store]` enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `store` feature flag (`vmux_sdk::store`).

## Core ECS Surface

- **Plugins**: `StorePlugin<S>`, `SchemaPlugin<S>`, `AutoSavePlugin<S>`, `DocumentPlugin<T>`, `RegisterDomainPlugin`, `TrackDomainPlugin`, `StoreValidatorPlugin`.
- **Attribute macro**: `#[vmux_store::store(...)]` (generates `Schema` implementation and domain tracking).
- **System sets**: `AutoSaveSet::{Track, Apply, Dispatch, Flush}`, `DocumentStoreSet::{Collect, Sync, Dispatch, Track}`.
- **Components & resources**: `AutoSave`, `AutoSavePolicy`, `AutoSavePaused`, `StorePath`, `State`, `Phase`, `Types<S>`, `DocumentStoreConfig<T>`, `DocumentStoreState<T>`, `StoreTicketClock`.
- **Events & messages**: `Dirty<S>`, `StoreWriteRequest`, `StoreWriteResult`, `DocumentLoaded<T>`, `DocumentSaved<T>`, `DocumentRecovered<T>`, `DocumentFlushRequest<T>`, `DocumentReloadRequest<T>`.
- **Validation**: `StoreValidator`, `StoreValidators`, `RestoreValidator`, `RestoreValidationError`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
