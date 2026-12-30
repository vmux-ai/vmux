use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;

use bevy_ecs::prelude::Resource;
use vmux_vm::{Settings, SettingsPaths};

use runtime_discovery::DiscoveredRuntime;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::{PlatformContainerUiPlugin, SUPPORTS_CONTAINER_VM};
#[cfg(target_os = "linux")]
pub(crate) use linux::{PlatformContainerUiPlugin, SUPPORTS_CONTAINER_VM};
#[cfg(target_os = "macos")]
pub(crate) use macos::{PlatformContainerUiPlugin, SUPPORTS_CONTAINER_VM};
#[cfg(target_os = "windows")]
pub(crate) use windows::{PlatformContainerUiPlugin, SUPPORTS_CONTAINER_VM};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod runtime_discovery;
#[cfg(target_os = "windows")]
mod windows;

const MAX_LOG_TAIL_BYTES: u64 = 65536;
pub(crate) const MAX_CACHE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerEnvConfig {
    pub docker_host: Option<String>,
    pub xdg_runtime_dir: Option<String>,
    pub home_dir: Option<PathBuf>,
    pub user_profile: Option<String>,
    pub local_app_data: Option<String>,
}

pub(crate) struct RegularLogOpenFlags(pub(crate) ());

pub(crate) struct DiscoveredContainerRuntime(pub(crate) Option<DiscoveredRuntime>);

pub(crate) struct RuntimeCommandConfigured(pub(crate) ());

pub(crate) struct EngineLogs(pub(crate) String);

impl TryFrom<&Settings> for EngineLogs {
    type Error = io::Error;

    fn try_from(settings: &Settings) -> io::Result<Self> {
        let mut logs = String::new();
        for path in [
            SettingsPaths::from(settings).log,
            settings.directory.join("guest.log"),
        ] {
            let meta = match fs::symlink_metadata(&path) {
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
            let _ = RegularLogOpenFlags::from(&mut options);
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
                opened.len().saturating_sub(MAX_LOG_TAIL_BYTES),
            ))?;
            let mut bytes = Vec::new();
            file.take(MAX_LOG_TAIL_BYTES).read_to_end(&mut bytes)?;
            logs.push_str(&String::from_utf8_lossy(&bytes));
        }
        Ok(Self(logs))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs as unix_fs;

    use super::*;
    use vmux_test::TempDir;

    #[test]
    fn read_caps_tail_to_64kib() {
        let dir = TempDir::new("vmux-container-tail").unwrap();
        let settings = Settings::from((dir.path(), dir.path()));
        let mut payload = vec![b'a'; 128 * 1024];
        payload.extend_from_slice(b"TAIL");
        dir.write_file("guest.log", payload).unwrap();
        let logs = EngineLogs::try_from(&settings).unwrap().0;
        assert_eq!(logs.len(), 65536);
        assert!(logs.ends_with("TAIL"));
    }

    #[cfg(unix)]
    #[test]
    fn read_rejects_symlinks_and_fifos() {
        let dir = TempDir::new("vmux-container-symlink").unwrap();
        let secret = dir.write_file("secret.txt", "top-secret").unwrap();
        let link = dir.join("guest.log");
        unix_fs::symlink(&secret, &link).unwrap();
        let settings = Settings::from((dir.path(), dir.path()));
        assert!(EngineLogs::try_from(&settings).is_err());

        fs::remove_file(&link).unwrap();
        let c_fifo = CString::new(link.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(EngineLogs::try_from(&settings).is_err());
    }
}
