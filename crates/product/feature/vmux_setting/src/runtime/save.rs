use bevy_app::{App, AppExit, Last, Plugin, Update};
use bevy_ecs::message::{MessageReader, Messages};
use bevy_ecs::prelude::*;
use tracing::warn;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_feature::settings::SettingsRegistry;

use super::persistence::{
    LastSelfWriteHash, SettingsFileLocation, SettingsPersistenceSet, SettingsSaveDebounce,
    SettingsSaveRequest, SettingsWriteRequest,
};
use super::{SettingsDefaults, SettingsDocument, SettingsSparseEncoder};

pub(super) struct SettingsSaveWake;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SettingsSaveSet;

pub(super) struct SettingsSavePlugin;

impl Plugin for SettingsSavePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<SettingsSaveWake>::default())
            .add_message::<AppExit>()
            .add_systems(
                Update,
                (request, flush, persist)
                    .chain()
                    .in_set(SettingsSaveSet)
                    .in_set(SettingsPersistenceSet),
            )
            .add_systems(Last, flush_on_exit);
    }
}

fn request(
    mut reader: MessageReader<SettingsSaveRequest>,
    mut debounce: Single<(Entity, &mut SettingsSaveDebounce)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    if reader.read().count() > 0 {
        let due = vmux_ecs::time::ClockOps(&clock).deadline(SettingsSaveDebounce::DEBOUNCE);
        debounce.1.due = Some(due);
        commands
            .entity(debounce.0)
            .insert(Deadline::<SettingsSaveWake>::at(due));
    }
}

fn flush(
    mut debounce: Single<(
        Entity,
        &mut SettingsSaveDebounce,
        Has<Deadline<SettingsSaveWake>>,
    )>,
    clock: Res<Clock>,
    registry: Res<SettingsRegistry>,
    document: Res<SettingsDocument>,
    defaults: Res<SettingsDefaults>,
    mut writes: MessageWriter<SettingsWriteRequest>,
    mut commands: Commands,
) {
    let Some(due) = debounce.1.due else {
        return;
    };
    let now = vmux_ecs::time::ClockOps(&clock).now();
    if now < due {
        if !debounce.2 {
            commands
                .entity(debounce.0)
                .insert(Deadline::<SettingsSaveWake>::at(due));
        }
        return;
    }
    debounce.1.due = None;
    commands
        .entity(debounce.0)
        .remove::<Deadline<SettingsSaveWake>>();
    let encoder = SettingsSparseEncoder {
        values: document.values.clone(),
        defaults: defaults.values.clone(),
        extra_ron: document.extra_ron.clone(),
    };
    match encoder.encode(&registry) {
        Ok(ron_bytes) => {
            writes.write(SettingsWriteRequest { ron_bytes });
        }
        Err(error) => warn!("settings: debounced save serialize failed: {error}"),
    }
}

fn flush_on_exit(world: &mut World) {
    let exiting = world
        .get_resource_mut::<Messages<AppExit>>()
        .is_some_and(|mut exits| exits.drain().next().is_some());
    if !exiting {
        return;
    }
    let debounce_entity = {
        let mut q = world.query::<(Entity, &SettingsSaveDebounce)>();
        q.iter(world)
            .find(|(_, debounce)| debounce.due.is_some())
            .map(|(entity, _)| entity)
    };
    let Some(debounce_entity) = debounce_entity else {
        return;
    };
    if let Some(mut debounce) = world.get_mut::<SettingsSaveDebounce>(debounce_entity) {
        debounce.due = None;
    }
    world
        .entity_mut(debounce_entity)
        .remove::<Deadline<SettingsSaveWake>>();

    let registry = world
        .get_resource::<SettingsRegistry>()
        .cloned()
        .unwrap_or_default();
    let mut values = world
        .get_resource::<SettingsDocument>()
        .map(|doc| doc.values.clone())
        .unwrap_or_default();
    let extra_ron = world
        .get_resource::<SettingsDocument>()
        .map(|doc| doc.extra_ron.clone())
        .unwrap_or_default();
    for entry in &registry.entries {
        let _ = (entry.snapshot_into_map)(world, &mut values);
    }
    let defaults = world
        .get_resource::<SettingsDefaults>()
        .map(|d| d.values.clone())
        .unwrap_or_default();
    let encoder = SettingsSparseEncoder {
        values,
        defaults,
        extra_ron,
    };
    let ron_bytes = match encoder.encode(&registry) {
        Ok(ron_bytes) => ron_bytes,
        Err(error) => {
            warn!("settings: exit save serialize failed: {error}");
            return;
        }
    };
    let Some(path) = world
        .query::<&SettingsFileLocation>()
        .iter(world)
        .next()
        .cloned()
    else {
        warn!("settings: no config path; cannot persist");
        return;
    };
    let hash_entity = world
        .query_filtered::<Entity, With<LastSelfWriteHash>>()
        .iter(world)
        .next();
    let bytes = ron_bytes.as_bytes();
    match vmux_path::AtomicFile::write(&path.0, bytes) {
        Ok(()) => {
            if let Some(entity) = hash_entity
                && let Some(mut last_hash) = world.get_mut::<LastSelfWriteHash>(entity)
            {
                *last_hash = LastSelfWriteHash::from(bytes);
            }
        }
        Err(error) => warn!("settings: failed to persist {}: {error}", path.0.display()),
    }
}

fn persist(
    mut reader: MessageReader<SettingsWriteRequest>,
    path: Option<Single<&SettingsFileLocation>>,
    mut last_hash: Single<&mut LastSelfWriteHash>,
) {
    for request in reader.read() {
        let Some(path) = path.as_deref() else {
            warn!("settings: no config path; cannot persist");
            continue;
        };
        let bytes = request.ron_bytes.as_bytes();
        match vmux_path::AtomicFile::write(&path.0, bytes) {
            Ok(()) => **last_hash = LastSelfWriteHash::from(bytes),
            Err(error) => warn!("settings: failed to persist {}: {error}", path.0.display()),
        }
    }
}
