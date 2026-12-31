# vmux_layout

Headless Bevy ECS pane topology, overlays, side panels, workspaces, and external surface layout primitives for Vmux.

## Features

- default (`[]`): Pure headless Bevy ECS layout (`LayoutPlugin`), owner-scoped pane trees (`Pane`, `PaneSplit`, `Hierarchy`, `SelectRequest`), overlays (`OverlayPlugin`), side panels (`SidePanelPlugin`), workspace tabs/stacks/zoom (`WorkspacePlugin`), and external window surfaces (`ExternalSurfacePlugin`). Zero UI, windowing, or browser dependencies.
- `geometry`: Optional flexbox geometry bundles (`PaneBundle`, `PaneSplitBundle`, `PaneSplitNode`) and `vmux_flex` synchronization for overlays, side panels, and external surfaces.
- `store`: Optional `vmux_store` schema registration (`PaneStore`, `StorePlugin`) for saving and restoring pane topologies.
- `contracts`: Optional `vmux_api::open_target::PaneDirection` conversions and directional sibling navigation on `Hierarchy`.

## Usage

Register `LayoutPlugin` to enable pane selection, overlays, side panels, workspace tabs/stacks, and external surface management:

```rust,ignore
app.add_plugins(vmux_layout::LayoutPlugin);
```
