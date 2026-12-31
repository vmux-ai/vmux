use std::collections::HashMap;
use std::path::PathBuf;

use crate::channel::{AsyncChannelPlugin, MessageSender};
use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::error::{ContextExt, Result as EcsResult, ResultSeverityExt};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use vmux_path::PathIdentity;

use crate::watch::{
    FileWatch, FileWatchEvent, FileWatchReconciled, FileWatchSet, WatchError, WatchMode,
    WatchReset, Watching,
};

pub(crate) use pipeline::{WatchCoalesceState, WatchCoalesceWake};

mod normalize;
mod pipeline;

pub(crate) struct WatchRuntimePlugin;

impl Plugin for WatchRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AsyncChannelPlugin::message::<FileWatchEvent>(),
            pipeline::WatchPipelinePlugin,
        ))
        .add_message::<FileWatchReconciled>()
        .configure_sets(
            Update,
            (FileWatchSet::Receive, FileWatchSet::Reconcile).chain(),
        )
        .add_systems(PreStartup, start)
        .add_systems(Update, reconcile.in_set(FileWatchSet::Reconcile));
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, With<WatchedPaths>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Watch runtime"), WatchedPaths::default()));
        }
    }
}

struct WatchHandle(RecommendedWatcher);

#[derive(Component, Default)]
pub(crate) struct WatchedPaths(pub(crate) HashMap<PathBuf, WatchMode>);

fn start(world: &mut World) -> EcsResult {
    if world.contains_non_send::<WatchHandle>() {
        return Ok(());
    }
    let Some(sender) = world
        .get_resource::<MessageSender<FileWatchEvent>>()
        .cloned()
    else {
        return Ok(());
    };
    let watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        if let Some(event) = FileWatchEvent::from_notify(result) {
            let _ = sender.send(event);
        }
    })
    .context("file watcher init failed")
    .warn()?;
    world.insert_non_send(WatchHandle(watcher));
    Ok(())
}

#[derive(QueryData)]
struct WatchRow {
    entity: Entity,
    watch: Ref<'static, FileWatch>,
    watching: Has<Watching>,
    reset: Has<WatchReset>,
    error: Option<&'static WatchError>,
}

fn reconcile(
    watches: Query<WatchRow>,
    handle: Option<NonSendMut<WatchHandle>>,
    mut registered_q: Query<&mut WatchedPaths>,
    mut reconciled: MessageWriter<FileWatchReconciled>,
    mut commands: Commands,
) {
    let (Some(mut handle), Some(mut registered)) = (handle, registered_q.iter_mut().next()) else {
        return;
    };
    let mut desired: HashMap<PathBuf, (WatchMode, bool)> = HashMap::new();
    let mut groups: HashMap<PathBuf, Vec<Entity>> = HashMap::new();
    for row in &watches {
        let path = PathBuf::from(PathIdentity::resolve(&row.watch.path));
        let entry = desired
            .entry(path.clone())
            .or_insert((row.watch.mode, false));
        if row.watch.mode == WatchMode::Recursive {
            entry.0 = WatchMode::Recursive;
        }
        entry.1 |= row.reset;
        groups.entry(path).or_default().push(row.entity);
    }
    let stale: Vec<PathBuf> = registered
        .0
        .keys()
        .filter(|path| !desired.contains_key(*path))
        .cloned()
        .collect();
    for path in stale {
        match handle.0.unwatch(&path) {
            Ok(()) => {}
            Err(error) if matches!(error.kind, notify::ErrorKind::WatchNotFound) => {}
            Err(error) => tracing::warn!(path = %path.display(), "file unwatch failed: {error}"),
        }
        registered.0.remove(&path);
    }
    for (path, (mode, reset)) in desired {
        let entities = &groups[&path];
        let recursive = match mode {
            WatchMode::NonRecursive => RecursiveMode::NonRecursive,
            WatchMode::Recursive => RecursiveMode::Recursive,
        };
        let sync_result = if registered.0.get(&path) == Some(&mode) && !reset {
            Ok(false)
        } else {
            let unwatch = if registered.0.contains_key(&path) {
                match handle.0.unwatch(&path) {
                    Ok(()) => Ok(()),
                    Err(e) if matches!(e.kind, notify::ErrorKind::WatchNotFound) => Ok(()),
                    Err(e) => Err(e.to_string()),
                }
            } else {
                Ok(())
            };
            unwatch.and_then(|()| {
                registered.0.remove(&path);
                handle
                    .0
                    .watch(&path, recursive)
                    .map_err(|e| e.to_string())?;
                registered.0.insert(path.clone(), mode);
                Ok(true)
            })
        };
        match sync_result {
            Ok(synced) => {
                let mut became_watching = synced;
                for &entity in entities {
                    let Ok(row) = watches.get(entity) else {
                        continue;
                    };
                    if !row.watching || row.reset || row.watch.is_changed() {
                        became_watching = true;
                    }
                    if !row.watching || row.reset || row.error.is_some() {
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
                    let Ok(row) = watches.get(entity) else {
                        continue;
                    };
                    if row.error.is_none_or(|current| current.0 != message) {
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
