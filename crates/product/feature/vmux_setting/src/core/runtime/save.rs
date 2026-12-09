use std::time::Instant;

use bevy_app::{App, AppExit, Last, Plugin, Update};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
use tracing::warn;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};

use super::persistence::{
    LastSelfWriteHash, SelfWriteDigest, SettingsPath, SettingsPersistenceSet, SettingsSaveDebounce,
    SettingsSaveRequest, SettingsWriteRequest,
};
use super::{AppSettings, SettingsDefaults};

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
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    if reader.read().count() > 0 {
        let due = clock.as_deref().map_or_else(
            || Instant::now() + SettingsSaveDebounce::DEBOUNCE,
            |clock| vmux_ecs::time::ClockOps(&clock).deadline(SettingsSaveDebounce::DEBOUNCE),
        );
        debounce.1.due = Some(due);
        if clock.is_some() {
            commands
                .entity(debounce.0)
                .insert(Deadline::<SettingsSaveWake>::at(due));
        }
    }
}

fn flush(
    mut debounce: Single<(
        Entity,
        &mut SettingsSaveDebounce,
        Has<Deadline<SettingsSaveWake>>,
    )>,
    clock: Option<Res<Clock>>,
    settings: Res<AppSettings>,
    defaults: Res<SettingsDefaults>,
    mut writes: MessageWriter<SettingsWriteRequest>,
    mut commands: Commands,
) {
    let Some(due) = debounce.1.due else {
        return;
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    if now < due {
        if !debounce.2 && clock.is_some() {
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
    match super::AppSettingsSparse(&settings).sparse_with_defaults(&defaults.0) {
        Ok(ron_bytes) => {
            writes.write(SettingsWriteRequest { ron_bytes });
        }
        Err(e) => warn!("settings: debounced save serialize failed: {e}"),
    }
}

struct SettingsDiskWriter<'a>(&'a str);

impl SettingsDiskWriter<'_> {
    fn write(&self, path: Option<&SettingsPath>, last_hash: &mut LastSelfWriteHash) {
        let Some(path) = path else {
            warn!("settings: no config path; cannot persist");
            return;
        };
        let bytes = self.0.as_bytes();
        let hash = SelfWriteDigest(bytes).compute();
        match vmux_path::AtomicFile::write(&path.0, bytes) {
            Ok(()) => last_hash.0 = Some(hash),
            Err(e) => warn!("settings: failed to persist {}: {e}", path.0.display()),
        }
    }
}

fn flush_on_exit(
    mut exits: MessageReader<AppExit>,
    debounce: Option<Single<(Entity, &mut SettingsSaveDebounce)>>,
    settings: Option<Res<AppSettings>>,
    defaults: Res<SettingsDefaults>,
    path: Option<Single<&SettingsPath>>,
    mut last_hash: Option<Single<&mut LastSelfWriteHash>>,
    mut commands: Commands,
) {
    if exits.read().next().is_none() {
        return;
    }
    let (Some(mut debounce), Some(settings)) = (debounce, settings) else {
        return;
    };
    if debounce.1.due.is_none() {
        return;
    }
    debounce.1.due = None;
    commands
        .entity(debounce.0)
        .remove::<Deadline<SettingsSaveWake>>();
    match super::AppSettingsSparse(&settings).sparse_with_defaults(&defaults.0) {
        Ok(ron_bytes) => {
            if let Some(last_hash) = last_hash.as_deref_mut() {
                SettingsDiskWriter(&ron_bytes).write(path.as_deref().copied(), last_hash);
            }
        }
        Err(e) => warn!("settings: exit save serialize failed: {e}"),
    }
}

fn persist(
    mut reader: MessageReader<SettingsWriteRequest>,
    path: Option<Single<&SettingsPath>>,
    mut last_hash: Single<&mut LastSelfWriteHash>,
) {
    for request in reader.read() {
        SettingsDiskWriter(&request.ron_bytes).write(path.as_deref().copied(), &mut last_hash);
    }
}
