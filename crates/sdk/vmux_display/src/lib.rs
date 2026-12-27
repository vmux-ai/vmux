use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Commands, Entity, Has, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query, Res,
    SystemSet, on_message,
};
use bevy_ecs::system::SystemParam;

pub use backend::{DisplayBackend, DisplaySnapshot};
pub use components::{
    DisplayBounds, DisplayChanged, DisplayConnected, DisplayDisconnected, DisplayId, DisplayName,
    DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea, PrimaryDisplay,
    RefreshDisplaysRequest,
};
pub use query::{DisplayInfo, DisplayPointHit, DisplayQuery, SortedDisplays};

mod backend;
mod components;
mod platform;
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
            .add_plugins(platform::PlatformDisplayPlugin)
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

type DisplayWriteQuery = (
    Entity,
    &'static DisplayId,
    &'static mut DisplayName,
    &'static mut DisplayBounds,
    &'static mut DisplayWorkArea,
    &'static mut DisplayScaleFactor,
    &'static mut DisplayRefreshRate,
    Has<PrimaryDisplay>,
);

#[derive(SystemParam)]
struct Reconciler<'w, 's> {
    commands: Commands<'w, 's>,
    existing: Query<'w, 's, DisplayWriteQuery>,
    connected: MessageWriter<'w, DisplayConnected>,
    changed: MessageWriter<'w, DisplayChanged>,
    disconnected: MessageWriter<'w, DisplayDisconnected>,
}

impl Reconciler<'_, '_> {
    fn apply(&mut self, snapshots: Vec<DisplaySnapshot>) {
        let mut incoming: Vec<DisplaySnapshot> = Vec::with_capacity(snapshots.len());
        let mut incoming_index: HashMap<DisplayId, usize> = HashMap::with_capacity(snapshots.len());
        for snapshot in snapshots {
            if let Some(&idx) = incoming_index.get(&snapshot.id) {
                incoming[idx] = snapshot;
            } else {
                incoming_index.insert(snapshot.id.clone(), incoming.len());
                incoming.push(snapshot);
            }
        }

        let mut matched: HashSet<DisplayId> = HashSet::with_capacity(incoming.len());
        for (
            entity,
            id,
            mut name,
            mut bounds,
            mut work_area,
            mut scale_factor,
            mut refresh_rate,
            has_primary,
        ) in &mut self.existing
        {
            let Some(&idx) = incoming_index.get(id) else {
                self.commands.entity(entity).despawn();
                self.disconnected
                    .write(DisplayDisconnected { id: id.clone() });
                continue;
            };
            if !matched.insert(id.clone()) {
                self.commands.entity(entity).despawn();
                continue;
            }
            let next = &incoming[idx];
            let mut modified = false;
            if *name != next.name {
                *name = next.name.clone();
                modified = true;
            }
            if *bounds != next.bounds {
                *bounds = next.bounds;
                modified = true;
            }
            if *work_area != next.work_area {
                *work_area = next.work_area;
                modified = true;
            }
            if *scale_factor != next.scale_factor {
                *scale_factor = next.scale_factor;
                modified = true;
            }
            if *refresh_rate != next.refresh_rate {
                *refresh_rate = next.refresh_rate;
                modified = true;
            }
            if has_primary != next.is_primary {
                if next.is_primary {
                    self.commands.entity(entity).insert(PrimaryDisplay);
                } else {
                    self.commands.entity(entity).remove::<PrimaryDisplay>();
                }
                modified = true;
            }
            if modified {
                self.changed.write(DisplayChanged {
                    id: id.clone(),
                    entity,
                });
            }
        }

        for snapshot in incoming {
            if matched.contains(&snapshot.id) {
                continue;
            }
            let id = snapshot.id.clone();
            let mut entity_cmd = self.commands.spawn((
                snapshot.id,
                snapshot.name,
                snapshot.bounds,
                snapshot.work_area,
                snapshot.scale_factor,
                snapshot.refresh_rate,
            ));
            if snapshot.is_primary {
                entity_cmd.insert(PrimaryDisplay);
            }
            let entity = entity_cmd.id();
            self.connected.write(DisplayConnected { id, entity });
        }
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

fn apply_pending(mut sampled: MessageReader<DisplaySnapshotsSampled>, mut reconciler: Reconciler) {
    for batch in sampled.read() {
        reconciler.apply(batch.0.clone());
    }
}
