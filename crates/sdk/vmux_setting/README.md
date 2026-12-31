# vmux_setting

Schema-driven typed settings state, sparse RON persistence, live reload, appearance resolution, and optional callback-driven Dioxus settings UI for Bevy ECS.

## Features

- `host` (default): Headless Bevy ECS runtime (`SettingPlugin`), sparse RON load/save with debounce and file watching, section registration, schema projection, and OS color-scheme tracking. Zero UI or browser dependencies.
- `ui`: Optional callback-driven Dioxus `SettingsView` components over `vmux_ui`.

## Usage

Register `SettingPlugin` alongside your `SettingsSectionPlugin<T>` sections to load, edit, validate, persist, and project typed settings:

```rust,ignore
app.add_plugins(vmux_setting::SettingPlugin);
```
