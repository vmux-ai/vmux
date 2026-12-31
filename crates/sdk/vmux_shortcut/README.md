# vmux_shortcut

Configurable keyboard shortcuts, chord dispatch, override persistence, live shortcut probing, and an optional Dioxus catalog view built on Bevy ECS.

## Features

- `host` (default): Headless Bevy ECS `ShortcutPlugin`, chord/direct keymap dispatch, `Settings` section, `OverridesDocument` persistence, global hotkey projection, key claims, and live probe/capture systems.
- `ui`: Pure callback-driven Dioxus `ui::Page` component for browsing, probing, rebinding, clearing, and resetting shortcuts.
- `--no-default-features`: Pure serializable (`serde` + `rkyv`) data contracts (`CatalogSnapshot`, `Group`, `Entry`, `BindingView`, `Stroke`, `Conflict`, `ProbeStatus`, `RebindTarget`) with zero UI, browser, or runtime dependencies.

## Entry Point

Add `ShortcutPlugin::default()` to a Bevy `App` and drive mutations via headless ECS `Message`s (`RebindRequest`, `ClearRequest`, `ResetRequest`, `ResetAllRequest`, `ProbePressRequest`, `ProbeClearRequest`, `CollectionViewRequest`, `RebindTargetRequest`, `KeyContextUpdate`).
