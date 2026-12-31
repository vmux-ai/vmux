# vmux_inspector

Headless Bevy ECS runtime inspector session state, live/remote/offline snapshot inspection, trace timeline controls, optional MCP tool dispatch, and optional callback-driven Dioxus UI views.

## Features

- `host` (default): Headless Bevy ECS runtime (`InspectorPlugin`), `Session` and `Snapshot` components, typed `Message` requests, local/service/socket runtime discovery, snapshot diffing, and post-mortem archive loading. Zero UI or browser dependencies.
- `tool`: Opt-in headless MCP `inspect_*` tool dispatch (`vmux_tool`).
- `ui`: Opt-in callback-driven Dioxus inspector views (`vmux_inspector::ui::Page`) built over `vmux_ui`.

## Usage

Register `InspectorPlugin` alongside `vmux_inspect::InspectProbePlugin` and `vmux_job::JobsPlugin`, then spawn a `Session` entity and drive it with typed messages:

```rust,ignore
app.add_plugins((
    vmux_job::JobsPlugin,
    vmux_inspect::InspectProbePlugin,
    vmux_inspector::InspectorPlugin,
));
```
