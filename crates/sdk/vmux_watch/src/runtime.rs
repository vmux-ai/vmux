use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::prelude::*;
use notify::{RecommendedWatcher, Watcher};
use vmux_channel::{AsyncChannelPlugin, MessageSender};
use vmux_path::PathIdentity;

use super::{
    FileWatch, FileWatchEvent, FileWatchReconciled, FileWatchSet, WatchError, WatchMode,
    WatchReset, Watching,
};

pub(crate) struct WatchRuntimePlugin;

impl Plugin for WatchRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AsyncChannelPlugin::message::<FileWatchEvent>())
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

pub(crate) struct WatchDriver {
    watcher: RecommendedWatcher,
    pub(crate) registered: HashMap<PathBuf, WatchMode>,
}

impl WatchDriver {
    fn new(sender: MessageSender<FileWatchEvent>) -> notify::Result<Self> {
        let watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
            if let Some(event) = FileWatchEvent::from_notify(result) {
                let _ = sender.send(event);
            }
        })?;
        Ok(Self {
            watcher,
            registered: HashMap::new(),
        })
    }

    fn is_watching(&self, path: &Path) -> bool {
        self.registered.contains_key(path)
    }

    fn unwatch_stale(&mut self, desired: &HashMap<PathBuf, (WatchMode, bool)>) {
        let stale: Vec<PathBuf> = self
            .registered
            .keys()
            .filter(|path| !desired.contains_key(*path))
            .cloned()
            .collect();
        for path in stale {
            match self.watcher.unwatch(&path) {
                Ok(()) => {}
                Err(error) if matches!(error.kind, notify::ErrorKind::WatchNotFound) => {}
                Err(error) => {
                    tracing::warn!(path = %path.display(), "file unwatch failed: {error}");
                }
            }
            self.registered.remove(&path);
        }
    }

    fn sync_path(&mut self, path: &Path, mode: WatchMode, reset: bool) -> Result<bool, String> {
        if let Some(&current) = self.registered.get(path) {
            if current == mode && !reset {
                return Ok(false);
            }
            match self.watcher.unwatch(path) {
                Ok(()) => {}
                Err(error) if matches!(error.kind, notify::ErrorKind::WatchNotFound) => {}
                Err(error) => return Err(error.to_string()),
            }
            self.registered.remove(path);
        }
        self.watcher
            .watch(path, mode.to_notify())
            .map_err(|error| error.to_string())?;
        self.registered.insert(path.to_path_buf(), mode);
        Ok(true)
    }
}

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
    match WatchDriver::new(sender) {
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
    driver.unwatch_stale(&desired);
    for (path, (mode, reset)) in desired {
        let entities = &groups[&path];
        match driver.sync_path(&path, mode, reset) {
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
                let still_watching = driver.is_watching(&path);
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
