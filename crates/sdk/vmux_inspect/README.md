# `vmux_inspect`

Renderer-free Bevy ECS inspection probe, plugin graph, redaction, snapshot diff engine, and built-in DevTools overlay state plugin.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). `vmux_inspect` provides both the full headless probe (`InspectProbePlugin`) for inspecting entities, resources, traces, snapshots, and plugin graphs across runtimes, and the lightweight overlay state machine (`InspectOverlayPlugin`) for in-app DevTools panels.

## Quickstart

```rust
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageReader, MessageWriter, Query};
use vmux_inspect::{
    InspectOverlayPlugin, InspectOverlaySet, InspectOverlayState, InspectSnapshot,
    InspectSnapshotUpdated, RefreshInspectSnapshotRequest, ToggleInspectOverlayRequest,
};

fn main() {
    let mut app = App::new();
    app.add_plugins(InspectOverlayPlugin)
        .add_systems(Startup, open_inspector)
        .add_systems(Update, read_snapshot.after(InspectOverlaySet::Snapshot));
    app.update();
}

fn open_inspector(
    mut toggle: MessageWriter<ToggleInspectOverlayRequest>,
    mut refresh: MessageWriter<RefreshInspectSnapshotRequest>,
) {
    toggle.write(ToggleInspectOverlayRequest);
    refresh.write(RefreshInspectSnapshotRequest);
}

fn read_snapshot(
    mut updated: MessageReader<InspectSnapshotUpdated>,
    state: Query<(&InspectOverlayState, &InspectSnapshot)>,
) {
    for _event in updated.read() {
        for (overlay, snapshot) in &state {
            let _ = (overlay.open, snapshot.entity_count, snapshot.revision);
        }
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with `InspectProbePlugin`, `InspectOverlayPlugin`, `TraceTapPlugin`, redaction, and snapshot diffing enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `inspect` feature flag (`vmux_sdk::inspect`).

## Core ECS Surface

- **Plugins**: `InspectProbePlugin`, `InspectOverlayPlugin`, `TraceTapPlugin`.
- **System sets**: `InspectProbeUpdateSet`, `InspectProbeSet::{Collect, Finish}`, `InspectOverlaySet::{Control, Events, Snapshot, Export}`.
- **Components**: `InspectWatchers`, `InspectSubscription`, `InspectProjection`, `RuntimeIdentity`, `PluginGraphCatalog`, `RedactionConfig`, `SnapshotRecord`, `CapturedSnapshot`, `InspectOverlayState`, `InspectSnapshot`, `TraceRing`, `TraceSession`, `PostMortemArchive`, `MobileInspectOptIn`, `MutationPolicy`.
- **Overlay messages**: `ToggleInspectOverlayRequest`, `SetInspectTabRequest`, `SetInspectFilterRequest`, `SelectInspectEntityRequest`, `RefreshInspectSnapshotRequest`, `RecordInspectEventRequest`, `ExportInspectJsonRequest`, `InspectSnapshotUpdated`.
- **Probe messages**: `InspectWorldRequest`/`Response`, `InspectEntityRequest`/`Response`, `InspectResourceRequest`/`Response`, `InspectGraphRequest`/`Response`, `InspectRuntimesRequest`/`Response`, `InspectSnapshotCaptureRequest`/`Captured`, `InspectDiffPrepareRequest`/`Prepared`, `InspectTraceControlRequest`/`QueryRequest`, `InspectMutateComponentRequest`/`RollbackMutationRequest`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
