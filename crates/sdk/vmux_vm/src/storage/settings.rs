use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ron::ser::{self, PrettyConfig};
use vmux_path::{AtomicFile, BoundedFile, FileCodecError};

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
        fs::create_dir_all(&settings.directory)?;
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
        SettingsFile(target.0.clone()).write_ron(settings)?;
        Ok(target.0)
    }

    pub(crate) fn load(path: &Path) -> io::Result<Settings> {
        let target = Self(path.to_path_buf());
        if let Some(settings) = SettingsFile(target.0.clone()).read_optional_ron()? {
            return Ok(settings);
        }
        if target.0.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let legacy = target.0.with_extension("json");
        let settings = SettingsFile(legacy.clone()).read_json()?;
        let _ = Self::save(&settings);
        let mut backup = legacy.as_os_str().to_os_string();
        backup.push(".migrated");
        let _ = fs::rename(&legacy, Path::new(&backup));
        Ok(settings)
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
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

struct SettingsFile(PathBuf);

impl SettingsFile {
    fn write_ron(&self, settings: &Settings) -> io::Result<()> {
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        AtomicFile::write_encoded(&self.0, settings, |settings| {
            ser::to_string_pretty(settings, pretty).map(|mut text| {
                text.push('\n');
                text
            })
        })
        .map_err(Self::codec_error)
    }

    fn read_optional_ron(&self) -> io::Result<Option<Settings>> {
        BoundedFile::read_optional_decoded_str(&self.0, 64 * 1024, |text| {
            ron::from_str::<Settings>(text)
        })
        .map_err(Self::codec_error)
    }

    fn read_json(&self) -> io::Result<Settings> {
        BoundedFile::read_decoded(&self.0, 64 * 1024, |bytes| serde_json::from_slice(bytes))
            .map_err(Self::codec_error)
    }

    fn codec_error<E: Error + Send + Sync + 'static>(error: FileCodecError<E>) -> io::Error {
        match error {
            FileCodecError::Io(error) => error,
            FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                io::Error::other(error)
            }
        }
    }
}
