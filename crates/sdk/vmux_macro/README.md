# `vmux_macro`

Procedural attribute macros for Vmux ECS plugins, system sets, typed UI/host contracts, pages, menus, stores, and channels.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Most applications consume these attributes through their re-exporting domain crates (`vmux_ecs`, `vmux_api`, `vmux_store`, `vmux_page`, `vmux_window`, `vmux_channel`, `vmux_feature`), or depend on `vmux_macro` directly for custom ECS primitives.

## Quickstart

```rust
use bevy_ecs::prelude::Message;

#[vmux_macro::system_set]
pub enum SyncSet {
    Ingest,
    Apply,
}

#[derive(Message, Clone)]
pub struct RefreshRequested;

#[vmux_macro::plugin(messages(RefreshRequested))]
pub struct SyncPlugin;
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Proc-macro crate exposing all Vmux attribute macros with no optional features |

Included unconditionally by [`vmux_sdk`](https://crates.io/crates/vmux_sdk) and re-exported by each domain crate that uses its attributes.

## Core Macro Surface

- **ECS & plugins**: `#[plugin]`, `#[system_set]`, `#[component]`, `#[phantom_default]`, `#[channels]`.
- **UI & wire contracts**: `#[contract]`, `#[ui_state]`, `#[ui_state_patch]`, `#[ui_event]`, `#[host_event]`, `#[agent]`, `#[bidirectional_event]`, `#[ui_event_variants]`, `#[service_message]`, `#[string_id]`, `#[variant_names]`.
- **Pages, menus & persistence**: `#[page]`, `#[menu]`, `#[store]`, `#[types]`.
- **Features, tools & CLI**: `#[feature_manifest]`, `#[cli_command]`, `#[command]`, `#[input]`, `#[extension_method]`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
