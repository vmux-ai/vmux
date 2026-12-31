# vmux_command

Headless Bevy ECS command runtime, palette state machine, fuzzy path completion, and `vmux_layout::Overlay`-backed command bar controller for Vmux.

## Features

- `host` (default): Headless Bevy ECS command runtime (`CommandPlugin`), scoped keymap dispatch, `Overlay`-mounted command bar controller, fuzzy path completion, and palette projection. Zero UI, windowing, or browser dependencies.
- `ui`: Optional Dioxus command bar UI re-exports (`CommandBarPanel`, `CommandBarUi`, `CommandPalette`, `PaletteProps`, `ResultRow`) over `vmux_ui`.

## Usage

Register `CommandPlugin` to enable command dispatch, scoped shortcut resolution, and (with `command_bar: true`) the `vmux_layout::Overlay`-mounted command bar controller:

```rust,ignore
app.add_plugins(vmux_command::CommandPlugin { command_bar: true });
```
