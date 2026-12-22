use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Commands, Entity, Has, IntoScheduleConfigs, MessageReader, MessageWriter, Query, Res, SystemSet,
};
use bevy_ecs::system::SystemParam;

pub use backend::{DisplayBackend, DisplaySnapshot};
pub use components::{
    DisplayBounds, DisplayChanged, DisplayConnected, DisplayDisconnected, DisplayId, DisplayName,
    DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea, PrimaryDisplay,
    RefreshDisplaysRequest,
};
pub use query::{DisplayInfo, Displays};

use crate::platform::{DisplayPlatform, Host};

mod backend;
mod components;
#[allow(dead_code)]
mod linux_codec;
#[allow(dead_code)]
mod linux_json;
mod platform;
mod query;
#[allow(dead_code)]
mod win32_codec;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisplaySet {
    Reconcile,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DisplayPlugin;

impl Plugin for DisplayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DisplayBackend>()
            .add_message::<RefreshDisplaysRequest>()
            .add_message::<DisplayConnected>()
            .add_message::<DisplayChanged>()
            .add_message::<DisplayDisconnected>()
            .add_systems(Startup, reconcile_startup.in_set(DisplaySet::Reconcile))
            .add_systems(Update, reconcile.in_set(DisplaySet::Reconcile));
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
    backend: Res<'w, DisplayBackend>,
    existing: Query<'w, 's, DisplayWriteQuery>,
    connected: MessageWriter<'w, DisplayConnected>,
    changed: MessageWriter<'w, DisplayChanged>,
    disconnected: MessageWriter<'w, DisplayDisconnected>,
}

impl Reconciler<'_, '_> {
    fn apply(&mut self) {
        let snapshots = match self.backend.as_ref() {
            DisplayBackend::Native => Host::query_displays(),
            DisplayBackend::Scripted(snapshots) => snapshots.clone(),
        };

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

fn reconcile_startup(mut reconciler: Reconciler) {
    reconciler.apply();
}

fn reconcile(mut requests: MessageReader<RefreshDisplaysRequest>, mut reconciler: Reconciler) {
    if requests.read().count() == 0 {
        return;
    }
    reconciler.apply();
}
