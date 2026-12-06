use std::io;
use std::path::PathBuf;

use vmux_vm::{Container as DockerContainer, Settings};

pub(crate) struct Cache(pub(crate) PathBuf);

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedInventory {
    version: u32,
    containers: Vec<DockerContainer>,
}

impl Cache {
    pub(crate) fn new(settings: &Settings) -> Self {
        Self(settings.directory.join("inventory.json"))
    }

    pub(crate) fn load(&self) -> io::Result<Vec<DockerContainer>> {
        let bytes = std::fs::read(&self.0)?;
        let saved: SavedInventory = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if saved.version != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported inventory cache version",
            ));
        }
        Ok(saved.containers)
    }

    pub(crate) fn save(&self, mut containers: Vec<DockerContainer>) -> io::Result<()> {
        for container in &mut containers {
            container.status.clear();
        }
        let saved = SavedInventory {
            version: 1,
            containers,
        };
        let bytes = serde_json::to_vec(&saved).map_err(io::Error::other)?;
        if std::fs::read(&self.0).is_ok_and(|current| current == bytes) {
            return Ok(());
        }
        if self.0.parent().is_none() {
            return Err(io::Error::other("missing inventory cache directory"));
        }
        vmux_path::AtomicFile::write(&self.0, &bytes)
    }
}
