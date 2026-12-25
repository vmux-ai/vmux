use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_path::PathIdentity;
use vmux_time::Clock;
use web_time::{Duration, Instant};

use crate::watch::{FileWatchEvent, FileWatchEventKind};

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

#[derive(Resource, Default)]
pub(super) struct AtomicSaveTracker {
    pending_by_dir: HashMap<PathBuf, Vec<Instant>>,
}

pub(super) struct NormalizedEvent {
    pub(super) paths: Vec<PathBuf>,
    pub(super) kind: FileWatchEventKind,
    pub(super) directory_removed: bool,
    pub(super) need_rescan: bool,
}

#[derive(SystemParam)]
pub(super) struct EventNormalizer<'w> {
    clock: Res<'w, Clock>,
    tracker: ResMut<'w, AtomicSaveTracker>,
}

impl EventNormalizer<'_> {
    pub(super) fn prune(&mut self) {
        let now = self.clock.now();
        self.tracker.pending_by_dir.retain(|_, expiries| {
            expiries.retain(|&expires_at| expires_at > now);
            !expiries.is_empty()
        });
    }

    pub(super) fn normalize(
        &mut self,
        event: &FileWatchEvent,
        watched_roots: &HashSet<PathBuf>,
    ) -> Option<NormalizedEvent> {
        if event.error.is_some() {
            return None;
        }
        let resolved: Vec<PathBuf> = event
            .paths
            .iter()
            .map(|path| PathBuf::from(PathIdentity::resolve(path)))
            .collect();
        if event.need_rescan {
            return Some(NormalizedEvent {
                paths: resolved,
                kind: event.kind,
                directory_removed: event.directory_removed,
                need_rescan: true,
            });
        }
        let expiry = self.clock.deadline(ATOMIC_RENAME_WINDOW);
        let (mut kept, mut saw_temp) = (Vec::with_capacity(resolved.len()), false);
        for path in resolved {
            if Self::is_temp(&path, watched_roots) {
                saw_temp = true;
                if let Some(parent) = path.parent() {
                    self.tracker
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
            return None;
        }
        let is_rename_or_create = matches!(
            event.kind,
            FileWatchEventKind::Renamed | FileWatchEventKind::Created
        );
        let paired_temp = saw_temp
            || (is_rename_or_create && kept.len() == 1 && self.consume_pending_temp(&kept[0]));
        Some(NormalizedEvent {
            paths: kept,
            kind: if paired_temp && is_rename_or_create {
                FileWatchEventKind::Modified
            } else {
                event.kind
            },
            directory_removed: !paired_temp && event.directory_removed,
            need_rescan: false,
        })
    }

    fn consume_pending_temp(&mut self, target: &Path) -> bool {
        let Some(expiries) = target
            .parent()
            .and_then(|parent| self.tracker.pending_by_dir.get_mut(parent))
        else {
            return false;
        };
        let now = self.clock.now();
        expiries.retain(|&expires_at| expires_at > now);
        expiries.pop().is_some()
    }

    fn is_temp(path: &Path, watched_roots: &HashSet<PathBuf>) -> bool {
        if watched_roots.contains(path) {
            return false;
        }
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            return false;
        };
        (name.starts_with(".tmp") && name.len() >= 7)
            || name.starts_with(".tmp.")
            || name.contains(".tmp.")
            || name.starts_with(".#")
            || (name.len() >= 3 && name.starts_with('#') && name.ends_with('#'))
            || name == "4913"
            || TEMP_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
    }
}
