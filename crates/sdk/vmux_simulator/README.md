# vmux_simulator

Headless Apple iOS Simulator provisioning, MJPEG streaming, HID touch/keyboard/clipboard control, video recording, visual regression diffing, live console log streaming, optional MCP tool dispatch, and optional callback-driven Dioxus UI built on Bevy ECS.

## Features

- `host` (default): Headless Bevy ECS runtime (`SimulatorPlugin`), `Session`, `Device`, `Axe`, and `Snapshot` components, typed `Message` requests, loopback frame streaming, and CoreSimulator hardware keyboard toggling. Zero UI or browser dependencies.
- `tool`: Opt-in headless MCP `simulator_*` tool input dispatch (`vmux_tool`).
- `ui`: Opt-in callback-driven Dioxus simulator mirror and console log pane (`vmux_simulator::ui::Page`, `vmux_simulator::ui::Callbacks`) built over `vmux_ui`.

## Usage

Register `SimulatorPlugin`, spawn a `Session` entity, and drive it with typed messages:

```rust,ignore
app.add_plugins((
    vmux_job::JobsPlugin,
    vmux_simulator::SimulatorPlugin::default(),
));
```
