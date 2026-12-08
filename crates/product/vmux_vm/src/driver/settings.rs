use std::io;
use std::path::{Path, PathBuf};

use crate::{Settings, SettingsPaths};

pub struct SettingsIo;

impl SettingsIo {
    pub fn validate(settings: &mut Settings) -> io::Result<()> {
        if settings.cpus == 0
            || settings.memory_mib < 512
            || !(1..=1024).contains(&settings.disk_gib)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid VM resources",
            ));
        }
        std::fs::create_dir_all(&settings.directory)?;
        settings.directory = settings.directory.canonicalize()?;
        settings.shared_directory = settings.shared_directory.canonicalize()?;
        if !settings.shared_directory.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "shared path must be a directory",
            ));
        }
        for path in [&settings.directory, &settings.shared_directory] {
            if path
                .to_str()
                .is_none_or(|path| path.chars().any(char::is_control))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "VM paths must be valid UTF-8 without control characters",
                ));
            }
        }
        if SettingsPaths(settings).guest_control().as_os_str().len() >= 104 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM directory is too long for a Unix socket",
            ));
        }
        Ok(())
    }

    pub fn save(settings: &Settings) -> io::Result<PathBuf> {
        let path = settings.directory.join("settings.json");
        let bytes = serde_json::to_vec_pretty(settings).map_err(io::Error::other)?;
        vmux_path::AtomicFile::write(&path, &bytes)?;
        Ok(path)
    }

    pub(crate) fn load(path: &Path) -> io::Result<Settings> {
        let bytes = crate::driver::process::ProcessFsDriver::read_regular_bounded(path, 64 * 1024)?;
        serde_json::from_slice(&bytes).map_err(io::Error::other)
    }

    pub fn clean_sockets(settings: &Settings) -> io::Result<()> {
        let paths = SettingsPaths(settings);
        for path in [
            paths.socket(),
            paths.transport_socket(),
            paths.control_socket(),
            paths.guest_control(),
            paths.network_socket(),
            paths.network_api(),
        ] {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}
