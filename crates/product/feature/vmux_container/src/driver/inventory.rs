use std::io;
use std::path::PathBuf;

use vmux_path::BoundedFile;
use vmux_vm::{Container as DockerContainer, Settings};

pub(crate) struct Cache(pub(crate) PathBuf);

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedInventory {
    version: u32,
    containers: Vec<DockerContainer>,
}

impl Cache {
    const MAX_CACHE_BYTES: u64 = 8 * 1024 * 1024;

    pub(crate) fn new(settings: &Settings) -> Self {
        Self(settings.directory.join("inventory.json"))
    }

    pub(crate) fn load(&self) -> io::Result<Vec<DockerContainer>> {
        let bytes = BoundedFile::read_regular(&self.0, Self::MAX_CACHE_BYTES)?;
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
        if BoundedFile::read_regular(&self.0, Self::MAX_CACHE_BYTES)
            .is_ok_and(|current| current == bytes)
        {
            return Ok(());
        }
        if self.0.parent().is_none() {
            return Err(io::Error::other("missing inventory cache directory"));
        }
        vmux_path::AtomicFile::write(&self.0, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn load_rejects_symlinks_and_fifos() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("other.json");
        std::fs::write(&target, "{\"version\":1,\"containers\":[]}").unwrap();
        let cache_path = dir.path().join("inventory.json");
        std::os::unix::fs::symlink(&target, &cache_path).unwrap();
        assert!(Cache(cache_path.clone()).load().is_err());

        std::fs::remove_file(&cache_path).unwrap();
        let c_fifo = std::ffi::CString::new(cache_path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(Cache(cache_path).load().is_err());
    }
}
