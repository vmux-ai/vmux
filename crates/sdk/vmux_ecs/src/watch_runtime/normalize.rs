use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;
use vmux_time::Clock;
use web_time::{Duration, Instant};

use crate::watch::{FileWatch, FileWatchEvent, FileWatchEventKind};

use super::pipeline::WatchPipelineSet;

const ATOMIC_RENAME_WINDOW: Duration = Duration::from_millis(250);

const TEMP_SUFFIXES: &[&str] = &[
    ".tmp",
    ".swp",
    ".swx",
    ".swo",
    ".part",
    ".partial",
    ".crdownload",
    "___jb_tmp___",
    "___jb_old___",
    "___jb_bak___",
    "~",
];

pub(super) struct WatchNormalizePlugin;

impl Plugin for WatchNormalizePlugin {
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, With<AtomicSaveTracker>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Watch normalize"), AtomicSaveTracker::default()));
        }
        app.add_message::<NormalizedEvent>()
            .add_systems(Update, receive_events.in_set(WatchPipelineSet::Normalize));
    }
}

#[derive(Component, Default)]
struct AtomicSaveTracker {
    pending_by_dir: HashMap<PathBuf, Vec<Instant>>,
}

#[derive(Message)]
pub(super) struct NormalizedEvent {
    pub(super) paths: Vec<PathBuf>,
    pub(super) kind: FileWatchEventKind,
    pub(super) directory_removed: bool,
    pub(super) need_rescan: bool,
}

fn receive_events(
    mut events: MessageReader<FileWatchEvent>,
    clock: Res<Clock>,
    mut trackers: Query<&mut AtomicSaveTracker>,
    watches: Query<&FileWatch>,
    mut output: MessageWriter<NormalizedEvent>,
) {
    let Some(mut tracker) = trackers.iter_mut().next() else {
        return;
    };
    let now = clock.now();
    tracker.pending_by_dir.retain(|_, expiries| {
        expiries.retain(|&expires_at| expires_at > now);
        !expiries.is_empty()
    });
    let watched_roots: HashSet<PathBuf> = watches
        .iter()
        .map(|watch| PathBuf::from(PathIdentity::resolve(&watch.path)))
        .collect();
    for event in events.read() {
        if event.error.is_some() {
            continue;
        }
        let resolved: Vec<PathBuf> = event
            .paths
            .iter()
            .map(|path| PathBuf::from(PathIdentity::resolve(path)))
            .collect();
        if event.need_rescan {
            output.write(NormalizedEvent {
                paths: resolved,
                kind: event.kind,
                directory_removed: event.directory_removed,
                need_rescan: true,
            });
            continue;
        }
        let expiry = clock.deadline(ATOMIC_RENAME_WINDOW);
        let (mut kept, mut saw_temp) = (Vec::with_capacity(resolved.len()), false);
        for path in resolved {
            let is_temp = !watched_roots.contains(&path)
                && path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .is_some_and(|name| {
                        (name.starts_with(".tmp") && name.len() >= 7)
                            || name.starts_with(".tmp.")
                            || name.contains(".tmp.")
                            || name.starts_with(".#")
                            || (name.len() >= 3 && name.starts_with('#') && name.ends_with('#'))
                            || name == "4913"
                            || TEMP_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
                    });
            if is_temp {
                saw_temp = true;
                if let Some(parent) = path.parent() {
                    tracker
                        .pending_by_dir
                        .entry(parent.to_path_buf())
                        .or_default()
                        .push(expiry);
                }
            } else {
                kept.push(path);
            }
        }
        if kept.is_empty() {
            continue;
        }
        let is_rename_or_create = matches!(
            event.kind,
            FileWatchEventKind::Renamed | FileWatchEventKind::Created
        );
        let consumed = !saw_temp
            && is_rename_or_create
            && kept.len() == 1
            && kept[0]
                .parent()
                .and_then(|parent| tracker.pending_by_dir.get_mut(parent))
                .is_some_and(|expiries| {
                    let now = clock.now();
                    expiries.retain(|&expires_at| expires_at > now);
                    expiries.pop().is_some()
                });
        let paired_temp = saw_temp || consumed;
        output.write(NormalizedEvent {
            paths: kept,
            kind: if paired_temp && is_rename_or_create {
                FileWatchEventKind::Modified
            } else {
                event.kind
            },
            directory_removed: !paired_temp && event.directory_removed,
            need_rescan: false,
        });
    }
}
