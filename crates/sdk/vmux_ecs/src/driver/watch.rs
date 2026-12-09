use std::path::Path;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use vmux_channel::MessageSender;

use crate::watch::{FileWatchEvent, WatchMode};

pub(crate) struct WatchDriver(pub(crate) RecommendedWatcher);

pub(crate) struct WatchIo;

impl WatchIo {
    pub(crate) fn open(sender: MessageSender<FileWatchEvent>) -> notify::Result<WatchDriver> {
        let watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
            if let Some(event) = FileWatchEvent::from_notify(result) {
                let _ = vmux_channel::MessageSenderOps(&sender).send(event);
            }
        })?;
        Ok(WatchDriver(watcher))
    }

    pub(crate) fn watch(
        driver: &mut WatchDriver,
        path: &Path,
        mode: WatchMode,
    ) -> Result<(), String> {
        let recursive = match mode {
            WatchMode::NonRecursive => RecursiveMode::NonRecursive,
            WatchMode::Recursive => RecursiveMode::Recursive,
        };
        driver
            .0
            .watch(path, recursive)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn unwatch(driver: &mut WatchDriver, path: &Path) -> Result<(), String> {
        match driver.0.unwatch(path) {
            Ok(()) => Ok(()),
            Err(error) if matches!(error.kind, notify::ErrorKind::WatchNotFound) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}
