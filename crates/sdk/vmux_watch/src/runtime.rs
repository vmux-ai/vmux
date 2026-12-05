use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::prelude::*;
use vmux_channel::{AsyncChannelPlugin, MessageSender};
use vmux_path::PathIdentity;

use super::{
    FileWatch, FileWatchEvent, FileWatchReconciled, FileWatchSet, WatchError, WatchMode,
    WatchReset, Watching,
};
use crate::driver::{self, WatchDriver};

pub(crate) struct WatchRuntimePlugin;

impl Plugin for WatchRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AsyncChannelPlugin::message::<FileWatchEvent>())
            .init_resource::<WatchedPaths>()
            .add_message::<FileWatchReconciled>()
            .configure_sets(
                Update,
                (FileWatchSet::Receive, FileWatchSet::Reconcile).chain(),
            )
            .add_systems(PreStartup, start)
            .add_systems(
                Update,
                (
                    invalidate.in_set(FileWatchSet::Receive),
                    reconcile.in_set(FileWatchSet::Reconcile),
                ),
            );
    }
}

#[derive(Resource, Default)]
pub(crate) struct WatchedPaths(pub(crate) HashMap<PathBuf, WatchMode>);

fn start(world: &mut World) {
    if world.contains_non_send::<WatchDriver>() {
        return;
    }
    let Some(sender) = world
        .get_resource::<MessageSender<FileWatchEvent>>()
        .cloned()
    else {
        return;
    };
    match driver::open(sender) {
        Ok(driver) => {
            world.insert_non_send(driver);
        }
        Err(error) => tracing::warn!("file watcher init failed: {error}"),
    }
}

fn invalidate(
    mut events: MessageReader<FileWatchEvent>,
    watches: Query<(Entity, &FileWatch), With<Watching>>,
    mut commands: Commands,
) {
    let mut removed = HashSet::new();
    for event in events.read() {
        if !event.directory_removed {
            continue;
        }
        for path in &event.paths {
            removed.insert(PathIdentity::resolve(path).into_path_buf());
        }
    }
    if removed.is_empty() {
        return;
    }
    for (entity, watch) in &watches {
        let resolved = PathIdentity::resolve(watch.path()).into_path_buf();
        if removed.iter().any(|path| resolved.starts_with(path)) {
            commands.entity(entity).insert(WatchReset);
        }
    }
}

type WatchEntries<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, FileWatch>,
        Has<Watching>,
        Has<WatchReset>,
        Option<&'static WatchError>,
    ),
>;

fn reconcile(
    watches: WatchEntries,
    driver: Option<NonSendMut<WatchDriver>>,
    mut registered: ResMut<WatchedPaths>,
    mut reconciled: MessageWriter<FileWatchReconciled>,
    mut commands: Commands,
) {
    let Some(mut driver) = driver else {
        return;
    };
    let mut desired: HashMap<PathBuf, (WatchMode, bool)> = HashMap::new();
    let mut groups: HashMap<PathBuf, Vec<Entity>> = HashMap::new();
    for (entity, watch, _, reset, _) in &watches {
        let path = PathIdentity::resolve(watch.path()).into_path_buf();
        let entry = desired.entry(path.clone()).or_insert((watch.mode(), false));
        if watch.mode() == WatchMode::Recursive {
            entry.0 = WatchMode::Recursive;
        }
        entry.1 |= reset;
        groups.entry(path).or_default().push(entity);
    }
    let stale: Vec<PathBuf> = registered
        .0
        .keys()
        .filter(|path| !desired.contains_key(*path))
        .cloned()
        .collect();
    for path in stale {
        if let Err(error) = driver::unwatch(&mut driver, &path) {
            tracing::warn!(path = %path.display(), "file unwatch failed: {error}");
        }
        registered.0.remove(&path);
    }
    for (path, (mode, reset)) in desired {
        let entities = &groups[&path];
        let sync = sync_watch(&mut driver, &mut registered.0, &path, mode, reset);
        match sync {
            Ok(synced) => {
                let mut became_watching = synced;
                for &entity in entities {
                    let Ok((_, watch, watching, entity_reset, error)) = watches.get(entity) else {
                        continue;
                    };
                    if !watching || entity_reset || watch.is_changed() {
                        became_watching = true;
                    }
                    if !watching || entity_reset || error.is_some() {
                        commands
                            .entity(entity)
                            .insert(Watching)
                            .remove::<(WatchError, WatchReset)>();
                    }
                }
                if became_watching {
                    reconciled.write(FileWatchReconciled { path });
                }
            }
            Err(message) => {
                let still_watching = registered.0.contains_key(&path);
                for &entity in entities {
                    let Ok((_, _, _, _, error)) = watches.get(entity) else {
                        continue;
                    };
                    if error.is_none_or(|current| current.message() != message) {
                        tracing::warn!(path = %path.display(), "file watch failed: {message}");
                        commands.entity(entity).insert(WatchError(message.clone()));
                    }
                    if !still_watching {
                        commands.entity(entity).remove::<(Watching, WatchReset)>();
                    }
                }
            }
        }
    }
}

fn sync_watch(
    driver: &mut WatchDriver,
    registered: &mut HashMap<PathBuf, WatchMode>,
    path: &std::path::Path,
    mode: WatchMode,
    reset: bool,
) -> Result<bool, String> {
    if let Some(&current) = registered.get(path) {
        if current == mode && !reset {
            return Ok(false);
        }
        driver::unwatch(driver, path)?;
        registered.remove(path);
    }
    driver::watch(driver, path, mode)?;
    registered.insert(path.to_path_buf(), mode);
    Ok(true)
}
