# vmux_vault

Encrypted local vault storage, recovery key management, headless Bevy ECS sync runtime, and optional callback-driven Dioxus components built over `vmux_ui`.

## Features

- `host` (default): Headless Bevy ECS runtime (`VaultPlugin`), `Registry`, `Session`, `SessionState`, `StatusProjection`, encrypted Git/cloud storage (`storage`), and typed `Message` requests for driving connections, syncs, recovery keys, and undoable deletions. Zero UI or browser dependencies.
- `ui`: Opt-in callback-driven Dioxus components (`vmux_vault::ui::Page`, `vmux_vault::ui::Callbacks`) built over `vmux_ui`.

## Usage

Register `VaultPlugin`, spawn a `Session` entity, and drive it with typed messages:

```rust,ignore
app.add_plugins(vmux_vault::VaultPlugin);
```
