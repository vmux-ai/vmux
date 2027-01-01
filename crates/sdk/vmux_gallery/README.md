# vmux_gallery

Interactive UI component catalog, RON story metadata browser, headless Bevy ECS preview runtime, and optional callback-driven Dioxus story gallery built over `vmux_ui`.

## Features

- `host` (default): Headless Bevy ECS runtime (`GalleryPlugin`), `Preview` and `Snapshot` components, and typed `Message` requests for driving story presets, controls, and interactive preview states. Zero UI or browser dependencies.
- `ui`: Opt-in callback-driven Dioxus component gallery (`vmux_gallery::ui::Page`) and interactive story previews built over `vmux_ui`.

## Usage

Register `GalleryPlugin`, spawn a `Preview` entity, and drive it with typed messages:

```rust,ignore
app.add_plugins(vmux_gallery::GalleryPlugin);
```
