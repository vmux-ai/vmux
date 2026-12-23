use bevy_ecs::prelude::Component;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use vmux_job::{CancelToken, Job};

#[derive(Clone)]
pub struct CreateTemporary {
    pub root: PathBuf,
    pub transfer: TemporaryTransfer,
}

impl Job for CreateTemporary {
    type Output = Result<(), String>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("temporary directory creation canceled".into());
        }
        std::fs::create_dir_all(&self.root).map_err(|error| error.to_string())?;
        let directory = tempfile::Builder::new()
            .prefix("vmux-staging")
            .tempdir_in(self.root)
            .map_err(|error| error.to_string())?;
        *self.transfer.0.lock().unwrap() = Some(TemporaryDirectory::from(directory));
        Ok(())
    }
}

#[derive(Component, Clone, Default)]
pub struct TemporaryTransfer(pub Arc<Mutex<Option<TemporaryDirectory>>>);

pub struct TemporaryTransferIo<'a>(pub &'a TemporaryTransfer);

impl TemporaryTransferIo<'_> {
    pub fn take(&self) -> Option<TemporaryDirectory> {
        self.0.0.lock().unwrap().take()
    }
}

#[derive(Component, Clone)]
pub struct TemporaryDirectory {
    pub path: PathBuf,
    directory: Arc<Directory>,
}

impl From<tempfile::TempDir> for TemporaryDirectory {
    fn from(directory: tempfile::TempDir) -> Self {
        let path = directory.path().to_path_buf();
        Self {
            path: path.clone(),
            directory: Arc::new(Directory {
                path,
                directory: Mutex::new(Some(directory)),
            }),
        }
    }
}

pub struct TemporaryDirectoryHandle<'a>(pub &'a TemporaryDirectory);

impl TemporaryDirectoryHandle<'_> {
    pub fn exclusive(&self) -> bool {
        Arc::strong_count(&self.0.directory) == 1
    }
}

struct Directory {
    path: PathBuf,
    directory: Mutex<Option<tempfile::TempDir>>,
}

impl Directory {
    fn close(&self) -> Result<(), String> {
        if let Some(directory) = self.directory.lock().unwrap().take() {
            return directory.close().map_err(|error| error.to_string());
        }
        match std::fs::remove_dir_all(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Clone)]
pub struct CloseTemporary {
    pub staging: TemporaryDirectory,
}

impl Job for CloseTemporary {
    type Output = Result<(), String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }

    fn run(self) -> Self::Output {
        self.staging.directory.close()
    }
}
