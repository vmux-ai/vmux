use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Commands, Entity, Has, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query, Res,
    SystemSet, on_message,
};
use bevy_ecs::query::QueryData;

pub use backend::{DisplayBackend, DisplaySnapshot};
pub use components::{
    DisplayBounds, DisplayChanged, DisplayConnected, DisplayDisconnected, DisplayId, DisplayName,
    DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea, PrimaryDisplay,
    RefreshDisplaysRequest,
};
pub use query::{DisplayInfo, DisplayPointHit, DisplayQuery, SortedDisplays};

use crate::platform::display::PlatformDisplayPlugin;

mod backend;
mod components;
mod query;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisplaySet {
    Reconcile,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DisplayStage {
    Sample,
    Apply,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct DisplaySnapshotsSampled(pub(crate) Vec<DisplaySnapshot>);

#[derive(Clone, Copy, Debug, Default)]
pub struct DisplayPlugin;

impl Plugin for DisplayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DisplayBackend>()
            .add_message::<DisplaySnapshotsSampled>()
            .add_message::<RefreshDisplaysRequest>()
            .add_message::<DisplayConnected>()
            .add_message::<DisplayChanged>()
            .add_message::<DisplayDisconnected>()
            .configure_sets(
                Startup,
                (DisplayStage::Sample, DisplayStage::Apply)
                    .chain()
                    .in_set(DisplaySet::Reconcile),
            )
            .configure_sets(
                Update,
                (DisplayStage::Sample, DisplayStage::Apply)
                    .chain()
                    .in_set(DisplaySet::Reconcile),
            )
            .add_plugins(PlatformDisplayPlugin)
            .add_systems(Startup, sample_scripted.in_set(DisplayStage::Sample))
            .add_systems(Startup, apply_pending.in_set(DisplayStage::Apply))
            .add_systems(
                Update,
                sample_scripted
                    .in_set(DisplayStage::Sample)
                    .run_if(on_message::<RefreshDisplaysRequest>),
            )
            .add_systems(Update, apply_pending.in_set(DisplayStage::Apply));
    }
}

fn sample_scripted(
    backend: Res<DisplayBackend>,
    mut sampled: MessageWriter<DisplaySnapshotsSampled>,
) {
    if let DisplayBackend::Scripted(snapshots) = backend.as_ref() {
        sampled.write(DisplaySnapshotsSampled(snapshots.clone()));
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct ExistingDisplay {
    entity: Entity,
    id: &'static DisplayId,
    name: &'static mut DisplayName,
    bounds: &'static mut DisplayBounds,
    work_area: &'static mut DisplayWorkArea,
    scale_factor: &'static mut DisplayScaleFactor,
    refresh_rate: &'static mut DisplayRefreshRate,
    has_primary: Has<PrimaryDisplay>,
}

fn apply_pending(
    mut sampled: MessageReader<DisplaySnapshotsSampled>,
    mut commands: Commands,
    mut existing: Query<ExistingDisplay>,
    mut connected: MessageWriter<DisplayConnected>,
    mut changed: MessageWriter<DisplayChanged>,
    mut disconnected: MessageWriter<DisplayDisconnected>,
) {
    for batch in sampled.read() {
        let snapshots = &batch.0;
        let mut incoming: Vec<&DisplaySnapshot> = Vec::with_capacity(snapshots.len());
        let mut incoming_index: HashMap<&DisplayId, usize> =
            HashMap::with_capacity(snapshots.len());
        for snapshot in snapshots {
            if let Some(&idx) = incoming_index.get(&snapshot.id) {
                incoming[idx] = snapshot;
            } else {
                incoming_index.insert(&snapshot.id, incoming.len());
                incoming.push(snapshot);
            }
        }
        let mut matched: HashSet<DisplayId> = HashSet::with_capacity(incoming.len());
        for mut item in &mut existing {
            let Some(&idx) = incoming_index.get(item.id) else {
                commands.entity(item.entity).despawn();
                disconnected.write(DisplayDisconnected {
                    id: item.id.clone(),
                });
                continue;
            };
            if !matched.insert(item.id.clone()) {
                commands.entity(item.entity).despawn();
                continue;
            }
            let next = incoming[idx];
            let mut modified = false;
            if *item.name != next.name {
                *item.name = next.name.clone();
                modified = true;
            }
            if *item.bounds != next.bounds {
                *item.bounds = next.bounds;
                modified = true;
            }
            if *item.work_area != next.work_area {
                *item.work_area = next.work_area;
                modified = true;
            }
            if *item.scale_factor != next.scale_factor {
                *item.scale_factor = next.scale_factor;
                modified = true;
            }
            if *item.refresh_rate != next.refresh_rate {
                *item.refresh_rate = next.refresh_rate;
                modified = true;
            }
            if item.has_primary != next.is_primary {
                if next.is_primary {
                    commands.entity(item.entity).insert(PrimaryDisplay);
                } else {
                    commands.entity(item.entity).remove::<PrimaryDisplay>();
                }
                modified = true;
            }
            if modified {
                changed.write(DisplayChanged {
                    id: item.id.clone(),
                    entity: item.entity,
                });
            }
        }
        for snapshot in incoming {
            if matched.contains(&snapshot.id) {
                continue;
            }
            let mut entity_cmd = commands.spawn((
                snapshot.id.clone(),
                snapshot.name.clone(),
                snapshot.bounds,
                snapshot.work_area,
                snapshot.scale_factor,
                snapshot.refresh_rate,
            ));
            if snapshot.is_primary {
                entity_cmd.insert(PrimaryDisplay);
            }
            let entity = entity_cmd.id();
            connected.write(DisplayConnected {
                id: snapshot.id.clone(),
                entity,
            });
        }
    }
}
