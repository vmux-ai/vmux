# vmux_container

Headless Bevy ECS Linux VM, Docker container/Compose lifecycle, log streaming, and HTTP/SQL explorer runtime with optional callback-driven Dioxus UI views.

## Features

- `host` (default): Headless Bevy ECS runtime (`ContainerPlugin`), `Session` / `HttpSession` / `SqlSession` entities, `Snapshot` / `HttpSnapshot` / `SqlSnapshot` / `LogFilter` components, typed `Message` requests, CLI command handling, and background inventory/log/query workers. Zero UI or browser dependencies.
- `ui`: Opt-in callback-driven Dioxus views (`vmux_container::ui::{Page, HttpExplorerView, SqlExplorerView}`) built over `vmux_ui`.

## Usage

Register `ContainerPlugin::default()` alongside `vmux_job::JobsPlugin`, then spawn a `Session`, `HttpSession`, or `SqlSession` entity and drive it with typed messages:

```rust,ignore
app.add_plugins((
    vmux_job::JobsPlugin,
    vmux_container::ContainerPlugin::default(),
));
```
