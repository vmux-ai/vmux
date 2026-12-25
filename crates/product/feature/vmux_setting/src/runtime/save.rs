use bevy_app::{App, AppExit, Last, Plugin, Update};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
use tracing::warn;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::watch::SuppressWatchPath;
use vmux_feature::settings::SettingsRegistry;

use super::persistence::{
    LastSelfWriteHash, SettingsFileLocation, SettingsPersistenceSet, SettingsSaveDebounce,
    SettingsSaveRequest, SettingsWriteRequest,
};
use super::{SettingsDefaults, SettingsDocument, SettingsSparseCodec};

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
                (
                    request.run_if(on_message::<SettingsSaveRequest>),
                    flush.run_if(debounce_pending),
                    persist
                        .pipe(record_write_hashes)
                        .run_if(on_message::<SettingsWriteRequest>),
                )
                    .chain()
                    .in_set(SettingsSaveSet)
                    .in_set(SettingsPersistenceSet),
            )
            .add_systems(Last, flush_on_exit.run_if(on_message::<AppExit>));
    }
}

fn debounce_pending(debounces: Query<&SettingsSaveDebounce>) -> bool {
    debounces.iter().any(|debounce| debounce.due.is_some())
}

fn request(
    mut reader: MessageReader<SettingsSaveRequest>,
    mut debounce: Single<(Entity, &mut SettingsSaveDebounce)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    if reader.read().count() > 0 {
        let due = clock.deadline(SettingsSaveDebounce::DEBOUNCE);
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
    codec: SettingsSparseCodec,
    mut writes: MessageWriter<SettingsWriteRequest>,
    mut commands: Commands,
) {
    let Some(due) = debounce.1.due else {
        return;
    };
    let now = clock.now();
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
    match codec.encode() {
        Ok(ron_bytes) => {
            writes.write(SettingsWriteRequest { ron_bytes });
        }
        Err(error) => warn!("settings: debounced save serialize failed: {error}"),
    }
}

fn flush_on_exit(world: &mut World) {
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
    let ron_bytes =
        match SettingsSparseCodec::encode_from(&registry, &values, &defaults, &extra_ron) {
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
            if world.contains_resource::<Messages<SuppressWatchPath>>() {
                world.write_message(SuppressWatchPath::new(&path.0).with_content_bytes(bytes));
            }
        }
        Err(error) => warn!("settings: failed to persist {}: {error}", path.0.display()),
    }
}

fn persist(
    mut reader: MessageReader<SettingsWriteRequest>,
    path: Option<Single<&SettingsFileLocation>>,
    mut suppressions: Option<MessageWriter<SuppressWatchPath>>,
) -> Vec<Result<LastSelfWriteHash, String>> {
    let mut outcomes = Vec::new();
    for request in reader.read() {
        let Some(path) = path.as_deref() else {
            outcomes.push(Err("settings: no config path; cannot persist".to_string()));
            continue;
        };
        let bytes = request.ron_bytes.as_bytes();
        let outcome = vmux_path::AtomicFile::write(&path.0, bytes)
            .map(|()| {
                if let Some(suppressions) = suppressions.as_mut() {
                    suppressions.write(SuppressWatchPath::new(&path.0).with_content_bytes(bytes));
                }
                LastSelfWriteHash::from(bytes)
            })
            .map_err(|error| format!("settings: failed to persist {}: {error}", path.0.display()));
        outcomes.push(outcome);
    }
    outcomes
}

fn record_write_hashes(
    In(outcomes): In<Vec<Result<LastSelfWriteHash, String>>>,
    mut last_hash: Single<&mut LastSelfWriteHash>,
) {
    for outcome in outcomes {
        match outcome {
            Ok(hash) => **last_hash = hash,
            Err(message) => warn!("{message}"),
        }
    }
}
