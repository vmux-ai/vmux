use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_time::Clock;

pub use model::{
    DEFAULT_MAX_EVENT_LOG, ExportInspectJsonRequest, InspectEntitySummary, InspectEventRecord,
    InspectOverlayState, InspectResourceSummary, InspectSnapshot, InspectSnapshotUpdated,
    InspectTab, RecordInspectEventRequest, RefreshInspectSnapshotRequest,
    SelectInspectEntityRequest, SetInspectFilterRequest, SetInspectTabRequest,
    ToggleInspectOverlayRequest,
};

mod control;
mod model;
mod snapshot;

pub struct InspectOverlayPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InspectOverlaySet {
    Control,
    Events,
    Snapshot,
    Export,
}

#[derive(Component)]
struct InspectOverlayRuntime;

impl Plugin for InspectOverlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Clock>()
            .add_message::<ToggleInspectOverlayRequest>()
            .add_message::<SetInspectTabRequest>()
            .add_message::<SetInspectFilterRequest>()
            .add_message::<SelectInspectEntityRequest>()
            .add_message::<RefreshInspectSnapshotRequest>()
            .add_message::<RecordInspectEventRequest>()
            .add_message::<ExportInspectJsonRequest>()
            .add_message::<InspectSnapshotUpdated>()
            .configure_sets(
                Update,
                (
                    InspectOverlaySet::Control,
                    InspectOverlaySet::Events,
                    InspectOverlaySet::Snapshot,
                    InspectOverlaySet::Export,
                )
                    .chain(),
            )
            .add_plugins((control::ControlPlugin, snapshot::SnapshotPlugin));
        let world = app.world_mut();
        let runtime = world
            .query_filtered::<Entity, With<InspectOverlayRuntime>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                world
                    .spawn((Name::new("Inspect overlay"), InspectOverlayRuntime))
                    .id()
            });
        if world
            .query::<&InspectOverlayState>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(InspectOverlayState::default());
        }
        if world
            .query::<&InspectSnapshot>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(runtime).insert(InspectSnapshot::default());
        }
        if world
            .query::<&model::OverlayCursor>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(model::OverlayCursor::default());
        }
    }
}
