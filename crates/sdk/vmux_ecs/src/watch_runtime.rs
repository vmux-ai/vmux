use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::prelude::*;
use vmux_channel::{AsyncChannelPlugin, MessageSender};
use vmux_path::PathIdentity;

use crate::driver::watch::{WatchDriver, WatchIo};
use crate::watch::{
    FileWatch, FileWatchEvent, FileWatchReconciled, FileWatchSet, WatchError, WatchMode,
    WatchReset, Watching,
};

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
    match WatchIo::open(sender) {
        Ok(driver) => {
            world.insert_non_send(driver);
        }
        Err(error) => tracing::warn!("file watcher init failed: {error}"),
    }
}

fn invalidate(
    mut events: MessageReader<FileWatchEvent>,
    watches: Query<(Entity, &FileWatch), With<Watching>>,
    mut reconciled: MessageWriter<FileWatchReconciled>,
    mut commands: Commands,
) {
    let mut removed = HashSet::new();
    let mut rescan_all = false;
    let mut rescan_paths = HashSet::new();
    for event in events.read() {
        if event.directory_removed {
            for path in &event.paths {
                removed.insert(PathIdentity::resolve(path).into_path_buf());
            }
        }
        if event.need_rescan {
            if event.paths.is_empty() {
                rescan_all = true;
            } else {
                for path in &event.paths {
                    rescan_paths.insert(PathIdentity::resolve(path).into_path_buf());
                }
            }
        }
    }
    if removed.is_empty() && !rescan_all && rescan_paths.is_empty() {
        return;
    }
    let mut emitted_rescan = HashSet::new();
    for (entity, watch) in &watches {
        let resolved = PathIdentity::resolve(&watch.path).into_path_buf();
        if removed.iter().any(|path| resolved.starts_with(path)) {
            commands.entity(entity).insert(WatchReset);
        }
        let needs_reconcile = rescan_all
            || rescan_paths
                .iter()
                .any(|path| resolved.starts_with(path) || path.starts_with(&resolved));
        if needs_reconcile && emitted_rescan.insert(resolved.clone()) {
            reconciled.write(FileWatchReconciled { path: resolved });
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
        let path = PathIdentity::resolve(&watch.path).into_path_buf();
        let entry = desired.entry(path.clone()).or_insert((watch.mode, false));
        if watch.mode == WatchMode::Recursive {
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
        if let Err(error) = WatchIo::unwatch(&mut driver, &path) {
            tracing::warn!(path = %path.display(), "file unwatch failed: {error}");
        }
        registered.0.remove(&path);
    }
    for (path, (mode, reset)) in desired {
        let entities = &groups[&path];
        let sync = match registered.0.get(&path).copied() {
            Some(current) if current == mode && !reset => Ok(false),
            Some(_) => WatchIo::unwatch(&mut driver, &path)
                .and_then(|()| {
                    registered.0.remove(&path);
                    WatchIo::watch(&mut driver, &path, mode)
                })
                .map(|()| {
                    registered.0.insert(path.clone(), mode);
                    true
                }),
            None => WatchIo::watch(&mut driver, &path, mode).map(|()| {
                registered.0.insert(path.clone(), mode);
                true
            }),
        };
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
                    if error.is_none_or(|current| current.0 != message) {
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
