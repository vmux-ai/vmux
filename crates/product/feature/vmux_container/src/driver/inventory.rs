use std::fs::OpenOptions;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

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

    fn read_bounded(&self) -> io::Result<Vec<u8>> {
        let meta = std::fs::symlink_metadata(&self.0)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "inventory cache must be a regular file",
            ));
        }
        if meta.len() > Self::MAX_CACHE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "inventory cache exceeds size limit",
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(&self.0)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() || opened.len() > Self::MAX_CACHE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "inventory cache must be a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(Self::MAX_CACHE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_CACHE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "inventory cache exceeds size limit",
            ));
        }
        Ok(bytes)
    }

    pub(crate) fn load(&self) -> io::Result<Vec<DockerContainer>> {
        let bytes = self.read_bounded()?;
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
        if self.read_bounded().is_ok_and(|current| current == bytes) {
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
