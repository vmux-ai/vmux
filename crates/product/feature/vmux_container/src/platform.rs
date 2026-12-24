use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

use bevy_app::App;
use bevy_ecs::prelude::Resource;
use vmux_path::{AtomicFile, BoundedFile};
use vmux_profile::storage::STORAGE_CATALOG;
use vmux_vm::{Container as DockerContainer, Settings, SettingsPaths};

use runtime_discovery::DiscoveredRuntime;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod runtime_discovery;
#[cfg(target_os = "windows")]
mod windows;

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedInventory {
    version: u32,
    containers: Vec<DockerContainer>,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerEnvConfig {
    pub docker_host: Option<String>,
    pub xdg_runtime_dir: Option<String>,
    pub home_dir: Option<PathBuf>,
    pub user_profile: Option<String>,
    pub local_app_data: Option<String>,
}

pub(crate) trait ContainerPlatform {
    const MAX_LOG_TAIL_BYTES: u64 = 65536;
    const MAX_CACHE_BYTES: u64 = 8 * 1024 * 1024;

    fn supports_container_vm() -> bool;

    fn apply_regular_log_open_flags(options: &mut OpenOptions);

    fn register_vm_ui(app: &mut App);

    fn register_explorer_ui(app: &mut App);

    fn discover_runtime(env: &ContainerEnvConfig) -> Option<DiscoveredRuntime>;

    fn configure_runtime_command(command: &mut Command);

    fn read_engine_logs(settings: &Settings) -> io::Result<String> {
        let mut logs = String::new();
        for path in [
            SettingsPaths::from(settings).log,
            settings.directory.join("guest.log"),
        ] {
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "VM log path must be a regular file",
                ));
            }
            let mut options = OpenOptions::new();
            options.read(true);
            Self::apply_regular_log_open_flags(&mut options);
            let mut file = match options.open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let opened = file.metadata()?;
            if !opened.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "VM log path must be a regular file",
                ));
            }
            file.seek(SeekFrom::Start(
                opened.len().saturating_sub(Self::MAX_LOG_TAIL_BYTES),
            ))?;
            let mut bytes = Vec::new();
            file.take(Self::MAX_LOG_TAIL_BYTES)
                .read_to_end(&mut bytes)?;
            logs.push_str(&String::from_utf8_lossy(&bytes));
        }
        Ok(logs)
    }

    fn inventory_cache_path(settings: &Settings) -> PathBuf {
        let file_name = STORAGE_CATALOG
            .iter()
            .find(|entry| entry.id == "container_inventory")
            .and_then(|entry| Path::new(entry.relative_path).file_name())
            .expect("container_inventory is registered in vmux_profile::storage");
        settings.directory.join(file_name)
    }

    fn load_inventory_cache(settings: &Settings) -> io::Result<Vec<DockerContainer>> {
        let path = Self::inventory_cache_path(settings);
        let bytes = BoundedFile::read_regular(&path, Self::MAX_CACHE_BYTES)?;
        let saved: SavedInventory = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if saved.version != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported inventory cache version",
            ));
        }
        Ok(saved.containers)
    }

    fn save_inventory_cache(
        settings: &Settings,
        mut containers: Vec<DockerContainer>,
    ) -> io::Result<()> {
        let path = Self::inventory_cache_path(settings);
        for container in &mut containers {
            container.status.clear();
        }
        let saved = SavedInventory {
            version: 1,
            containers,
        };
        let bytes = serde_json::to_vec(&saved).map_err(io::Error::other)?;
        if BoundedFile::read_regular(&path, Self::MAX_CACHE_BYTES)
            .is_ok_and(|current| current == bytes)
        {
            return Ok(());
        }
        if path.parent().is_none() {
            return Err(io::Error::other("missing inventory cache directory"));
        }
        AtomicFile::write(&path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_test::TestTempDir;

    #[test]
    fn read_caps_tail_to_64kib() {
        let dir = TestTempDir::new("vmux-container-tail").unwrap();
        let settings = Settings::new(dir.path(), dir.path());
        let mut payload = vec![b'a'; 128 * 1024];
        payload.extend_from_slice(b"TAIL");
        dir.write_file("guest.log", payload).unwrap();
        let logs = Host::read_engine_logs(&settings).unwrap();
        assert_eq!(logs.len(), 65536);
        assert!(logs.ends_with("TAIL"));
    }

    #[cfg(unix)]
    #[test]
    fn read_rejects_symlinks_and_fifos() {
        let dir = TestTempDir::new("vmux-container-symlink").unwrap();
        let secret = dir.write_file("secret.txt", "top-secret").unwrap();
        let link = dir.join("guest.log");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        let settings = Settings::new(dir.path(), dir.path());
        assert!(Host::read_engine_logs(&settings).is_err());

        std::fs::remove_file(&link).unwrap();
        let c_fifo = std::ffi::CString::new(link.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(Host::read_engine_logs(&settings).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn load_rejects_symlinks_and_fifos() {
        let dir = TestTempDir::new("vmux-container-cache-link").unwrap();
        let target = dir
            .write_file("other.json", "{\"version\":1,\"containers\":[]}")
            .unwrap();
        let settings = Settings::new(dir.path(), dir.path());
        let cache_path = Host::inventory_cache_path(&settings);
        std::os::unix::fs::symlink(&target, &cache_path).unwrap();
        assert!(Host::load_inventory_cache(&settings).is_err());

        std::fs::remove_file(&cache_path).unwrap();
        let c_fifo = std::ffi::CString::new(cache_path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(Host::load_inventory_cache(&settings).is_err());
    }
}
