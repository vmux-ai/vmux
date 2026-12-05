use std::collections::HashMap;
use std::path::{Path, PathBuf};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use vmux_channel::MessageSender;

use crate::{FileWatchEvent, WatchMode};

pub(crate) struct WatchDriver {
    watcher: RecommendedWatcher,
    pub(crate) registered: HashMap<PathBuf, WatchMode>,
}

impl WatchDriver {
    pub(crate) fn new(sender: MessageSender<FileWatchEvent>) -> notify::Result<Self> {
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

    pub(crate) fn is_watching(&self, path: &Path) -> bool {
        self.registered.contains_key(path)
    }

    pub(crate) fn unwatch_stale(&mut self, desired: &HashMap<PathBuf, (WatchMode, bool)>) {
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

    pub(crate) fn sync_path(
        &mut self,
        path: &Path,
        mode: WatchMode,
        reset: bool,
    ) -> Result<bool, String> {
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
            .watch(path, Self::recursive_mode(mode))
            .map_err(|error| error.to_string())?;
        self.registered.insert(path.to_path_buf(), mode);
        Ok(true)
    }

    fn recursive_mode(mode: WatchMode) -> RecursiveMode {
        match mode {
            WatchMode::NonRecursive => RecursiveMode::NonRecursive,
            WatchMode::Recursive => RecursiveMode::Recursive,
        }
    }
}
