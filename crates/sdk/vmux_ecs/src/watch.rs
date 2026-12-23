use std::path::PathBuf;

use crate::watch_runtime::WatchRuntimePlugin;
#[cfg(test)]
use crate::watch_runtime::WatchedPaths;
#[cfg(test)]
use bevy_app::App;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_path::PathIdentity;

#[vmux_macro::plugin(requires(WatchRuntimePlugin), non_unique)]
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
pub struct FileWatchReconciled {
    pub path: PathBuf,
}

fn clear_state(mut world: DeferredWorld, context: HookContext) {
    world
        .commands()
        .entity(context.entity)
        .try_remove::<(Watching, WatchError, WatchReset)>();
}

#[cfg(test)]
mod tests;
