use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use bevy_ecs::prelude::*;
use vmux_time::Instant;

use crate::watch::FileWatchEventKind;

pub(super) const ATOMIC_RENAME_WINDOW: Duration = Duration::from_millis(250);

pub(super) const TEMP_SUFFIXES: &[&str] = &[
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

#[derive(Component, Default)]
pub(super) struct AtomicSaveTracker {
    pub(super) pending_by_dir: HashMap<PathBuf, Vec<Instant>>,
}

#[derive(Message)]
pub(super) struct NormalizedEvent {
    pub(super) paths: Vec<PathBuf>,
    pub(super) kind: FileWatchEventKind,
    pub(super) directory_removed: bool,
    pub(super) need_rescan: bool,
}
