use std::io;
use std::path::{Path, PathBuf};

use super::fs::RegularFile;
use crate::{Settings, SettingsPaths};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsIo(PathBuf);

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
        if SettingsPaths::from(&*settings)
            .guest_control
            .as_os_str()
            .len()
            >= 104
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM directory is too long for a Unix socket",
            ));
        }
        Ok(())
    }

    pub fn save(settings: &Settings) -> io::Result<PathBuf> {
        let target = Self(settings.directory.join("settings.ron"));
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ron::ser::to_string_pretty(settings, pretty).map_err(io::Error::other)?;
        text.push('\n');
        vmux_path::AtomicFile::write(&target.0, text.as_bytes())?;
        Ok(target.0)
    }

    pub(crate) fn load(path: &Path) -> io::Result<Settings> {
        let target = Self(path.to_path_buf());
        match RegularFile::new(&target.0).read_bounded(64 * 1024) {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                ron::from_str(text).map_err(io::Error::other)
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && target.0.extension().and_then(|ext| ext.to_str()) == Some("ron") =>
            {
                let legacy = target.0.with_extension("json");
                let bytes = RegularFile::new(&legacy).read_bounded(64 * 1024)?;
                let settings: Settings =
                    serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                let _ = Self::save(&settings);
                let mut backup = legacy.as_os_str().to_os_string();
                backup.push(".migrated");
                let _ = std::fs::rename(&legacy, Path::new(&backup));
                Ok(settings)
            }
            Err(error) => Err(error),
        }
    }

    pub fn clean_sockets(settings: &Settings) -> io::Result<()> {
        let paths = SettingsPaths::from(settings);
        for path in [
            paths.socket,
            paths.transport_socket,
            paths.control_socket,
            paths.guest_control,
            paths.network_socket,
            paths.network_api,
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
