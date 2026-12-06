use std::time::Instant;

use bevy_app::AppExit;
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::*;
use tracing::warn;

use super::persistence::{
    LastSelfWriteHash, SettingsPath, SettingsSaveDebounce, SettingsSaveRequest,
    SettingsWriteRequest,
};
use super::{AppSettings, SettingsDefaults};

pub(super) struct SettingsSaveWake;

pub(super) fn request_settings_save(
    mut reader: MessageReader<SettingsSaveRequest>,
    mut debounce: Single<(Entity, &mut SettingsSaveDebounce)>,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut commands: Commands,
) {
    if reader.read().count() > 0 {
        debounce.1.due = Some(Instant::now() + SettingsSaveDebounce::DEBOUNCE);
        if let Some(clock) = clock {
            commands.entity(debounce.0).insert(
                vmux_ecs::time::Deadline::<SettingsSaveWake>::after(
                    &clock,
                    SettingsSaveDebounce::DEBOUNCE,
                ),
            );
        }
    }
}

pub(super) fn flush_settings_save(
    mut debounce: Single<(Entity, &mut SettingsSaveDebounce)>,
    settings: Res<AppSettings>,
    defaults: Res<SettingsDefaults>,
    mut writes: MessageWriter<SettingsWriteRequest>,
    mut commands: Commands,
) {
    let Some(due) = debounce.1.due else {
        return;
    };
    if Instant::now() < due {
        return;
    }
    debounce.1.due = None;
    commands
        .entity(debounce.0)
        .remove::<vmux_ecs::time::Deadline<SettingsSaveWake>>();
    match settings.sparse_with_defaults(&defaults.0) {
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
        let hash = LastSelfWriteHash::compute(bytes);
        last_hash.0 = Some(hash);
        if let Err(e) = vmux_path::AtomicFile::write(&path.0, bytes) {
            warn!("settings: failed to persist {}: {e}", path.0.display());
        }
    }
}

pub(super) fn flush_settings_save_on_exit(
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
        .remove::<vmux_ecs::time::Deadline<SettingsSaveWake>>();
    match settings.sparse_with_defaults(&defaults.0) {
        Ok(ron_bytes) => {
            if let Some(last_hash) = last_hash.as_deref_mut() {
                SettingsDiskWriter(&ron_bytes).write(path.as_deref().copied(), last_hash);
            }
        }
        Err(e) => warn!("settings: exit save serialize failed: {e}"),
    }
}

pub(super) fn persist_settings_to_disk(
    mut reader: MessageReader<SettingsWriteRequest>,
    path: Option<Single<&SettingsPath>>,
    mut last_hash: Single<&mut LastSelfWriteHash>,
) {
    for request in reader.read() {
        SettingsDiskWriter(&request.ron_bytes).write(path.as_deref().copied(), &mut last_hash);
    }
}
