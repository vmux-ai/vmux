use std::path::{Path, PathBuf};

#[cfg(test)]
use crate::watch_runtime::WatchedPaths;
use crate::watch_runtime::{WatchCoalesceState, WatchCoalesceWake, WatchRuntimePlugin};
#[cfg(test)]
use bevy_app::App;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_ecs::world::DeferredWorld;
use vmux_path::PathIdentity;
use vmux_time::{Clock, Deadline};
use web_time::{Duration, Instant};

#[vmux_macro::plugin(requires(vmux_time::TimePlugin, WatchRuntimePlugin), non_unique)]
pub struct FileWatchPlugin;

#[vmux_macro::system_set]
pub enum FileWatchSet {
    Receive,
    Reconcile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WatchMode {
    NonRecursive,
    Recursive,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(on_remove = clear_state)]
pub struct FileWatch {
    pub path: PathBuf,
    pub mode: WatchMode,
}

impl FileWatch {
    pub fn recursive(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            mode: WatchMode::Recursive,
        }
    }

    pub fn non_recursive(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            mode: WatchMode::NonRecursive,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct Watching;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WatchError(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct WatchReset;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WatchTargetFile(pub PathBuf);

impl WatchTargetFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(PathBuf::from(PathIdentity::resolve(path.into())))
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchCoalesce {
    pub window: Duration,
    pub max_latency: Option<Duration>,
    pub max_paths: Option<usize>,
}

impl WatchCoalesce {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            max_latency: None,
            max_paths: None,
        }
    }

    pub fn with_max_latency(mut self, max_latency: Duration) -> Self {
        self.max_latency = Some(max_latency);
        self
    }

    pub fn with_max_paths(mut self, max_paths: usize) -> Self {
        self.max_paths = Some(max_paths);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WatchContentHash(pub u64);

impl From<&[u8]> for WatchContentHash {
    fn from(bytes: &[u8]) -> Self {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self(hash)
    }
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct SuppressWatchPath {
    pub path: PathBuf,
    pub ttl: Duration,
    pub content_hash: Option<WatchContentHash>,
    pub author: Option<Entity>,
}

impl SuppressWatchPath {
    pub const DEFAULT_TTL: Duration = Duration::from_secs(2);

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: PathBuf::from(PathIdentity::resolve(path.into())),
            ttl: Self::DEFAULT_TTL,
            content_hash: None,
            author: None,
        }
    }

    pub fn resolved(path: PathBuf) -> Self {
        Self {
            path,
            ttl: Self::DEFAULT_TTL,
            content_hash: None,
            author: None,
        }
    }

    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    pub fn with_content_hash(mut self, hash: WatchContentHash) -> Self {
        self.content_hash = Some(hash);
        self
    }

    pub fn with_content_bytes(mut self, bytes: &[u8]) -> Self {
        self.content_hash = Some(WatchContentHash::from(bytes));
        self
    }

    pub fn with_author(mut self, author: Entity) -> Self {
        self.author = Some(author);
        self
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WatchSuppression {
    pub path: PathBuf,
    pub expires_at: Instant,
    pub content_hash: Option<WatchContentHash>,
    pub author: Option<Entity>,
}

#[derive(SystemParam)]
pub struct WatchSuppressions<'w, 's> {
    clock: Option<Res<'w, Clock>>,
    suppressions: Query<'w, 's, &'static WatchSuppression>,
}

impl WatchSuppressions<'_, '_> {
    pub fn is_suppressed(&self, path: &Path) -> bool {
        let Some(clock) = self.clock.as_deref() else {
            return false;
        };
        let now = clock.now();
        let resolved = PathBuf::from(PathIdentity::resolve(path));
        self.suppressions
            .iter()
            .any(|entry| entry.path == resolved && entry.expires_at > now && entry.author.is_none())
    }

    pub fn is_suppressed_for(&self, viewer: Entity, path: &Path) -> bool {
        let Some(clock) = self.clock.as_deref() else {
            return false;
        };
        let now = clock.now();
        let resolved = PathBuf::from(PathIdentity::resolve(path));
        self.suppressions.iter().any(|entry| {
            entry.path == resolved
                && entry.expires_at > now
                && (entry.author.is_none() || entry.author == Some(viewer))
        })
    }

    pub fn matches_content(&self, path: &Path, hash: WatchContentHash) -> bool {
        let Some(clock) = self.clock.as_deref() else {
            return false;
        };
        let now = clock.now();
        let resolved = PathBuf::from(PathIdentity::resolve(path));
        self.suppressions.iter().any(|entry| {
            entry.path == resolved && entry.expires_at > now && entry.content_hash == Some(hash)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileWatchEventKind {
    Created,
    Modified,
    Removed,
    Renamed,
    Other,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FileWatchEvent {
    pub paths: Vec<PathBuf>,
    pub kind: FileWatchEventKind,
    pub directory_removed: bool,
    pub need_rescan: bool,
    pub error: Option<String>,
}

impl FileWatchEvent {
    pub fn changed(paths: Vec<PathBuf>, kind: FileWatchEventKind) -> Self {
        Self {
            paths,
            kind,
            directory_removed: false,
            need_rescan: false,
            error: None,
        }
    }

    pub fn directory_removed(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            kind: FileWatchEventKind::Removed,
            directory_removed: true,
            need_rescan: false,
            error: None,
        }
    }

    pub fn rescan(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            kind: FileWatchEventKind::Other,
            directory_removed: false,
            need_rescan: true,
            error: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            paths: Vec::new(),
            kind: FileWatchEventKind::Other,
            directory_removed: false,
            need_rescan: false,
            error: Some(message.into()),
        }
    }

    pub(crate) fn from_notify(result: notify::Result<notify::Event>) -> Option<Self> {
        match result {
            Ok(event) if matches!(event.kind, notify::EventKind::Access(_)) => None,
            Ok(event) => {
                let need_rescan = event.need_rescan();
                let kind = match event.kind {
                    notify::EventKind::Create(_) => FileWatchEventKind::Created,
                    notify::EventKind::Modify(notify::event::ModifyKind::Name(_)) => {
                        FileWatchEventKind::Renamed
                    }
                    notify::EventKind::Modify(_) => FileWatchEventKind::Modified,
                    notify::EventKind::Remove(_) => FileWatchEventKind::Removed,
                    notify::EventKind::Any
                    | notify::EventKind::Other
                    | notify::EventKind::Access(_) => FileWatchEventKind::Other,
                };
                let directory_removed = matches!(
                    event.kind,
                    notify::EventKind::Remove(_)
                        | notify::EventKind::Modify(notify::event::ModifyKind::Name(
                            notify::event::RenameMode::From
                                | notify::event::RenameMode::Both
                                | notify::event::RenameMode::Any
                        ))
                );
                let paths = event
                    .paths
                    .into_iter()
                    .map(|path| PathBuf::from(PathIdentity::resolve(path)))
                    .collect();
                Some(Self {
                    paths,
                    kind,
                    directory_removed,
                    need_rescan,
                    error: None,
                })
            }
            Err(error) => Some(Self::error(error.to_string())),
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FileWatchBatch {
    pub watcher: Entity,
    pub root: PathBuf,
    pub changes: Vec<(PathBuf, FileWatchEventKind)>,
    pub need_rescan: bool,
    pub overflow: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FileWatchReconciled {
    pub path: PathBuf,
}

fn clear_state(mut world: DeferredWorld, context: HookContext) {
    world.commands().entity(context.entity).try_remove::<(
        Watching,
        WatchError,
        WatchReset,
        WatchCoalesceState,
        Deadline<WatchCoalesceWake>,
    )>();
}

#[cfg(test)]
mod tests;
