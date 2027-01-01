use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ron::ser::{self, PrettyConfig};
use vmux_path::{AtomicEncoded, BoundedRegular, FileCodecError};

use crate::{Settings, SettingsPaths};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsIo(pub PathBuf);

impl TryFrom<&mut Settings> for SettingsIo {
    type Error = io::Error;

    fn try_from(settings: &mut Settings) -> io::Result<Self> {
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
        Ok(Self(settings.directory.join("settings.ron")))
    }
}

impl TryFrom<&Settings> for SettingsIo {
    type Error = io::Error;

    fn try_from(settings: &Settings) -> io::Result<Self> {
        let target = Self(settings.directory.join("settings.ron"));
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        AtomicEncoded::try_from((target.0.as_path(), settings, |settings: &Settings| {
            ser::to_string_pretty(settings, pretty).map(|mut text| {
                text.push('\n');
                text
            })
        }))
        .map(|_| ())
        .map_err(|error| match error {
            FileCodecError::Io(error) => error,
            FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                io::Error::other(error)
            }
        })?;
        Ok(target)
    }
}

impl TryFrom<SettingsPaths> for SettingsIo {
    type Error = io::Error;

    fn try_from(paths: SettingsPaths) -> io::Result<Self> {
        let socket = paths.socket.clone();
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
        Ok(Self(socket))
    }
}

impl TryFrom<&Path> for Settings {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let target = path.to_path_buf();
        let existing = Option::<String>::try_from(BoundedRegular(target.as_ref(), 64 * 1024))
            .map_err(FileCodecError::Io)
            .and_then(|opt| {
                opt.map(|text| {
                    let text: &str = &text;
                    ({ ron::from_str::<Settings>(text) }).map_err(FileCodecError::Decode)
                })
                .transpose()
            })
            .map_err(|error| match error {
                FileCodecError::Io(error) => error,
                FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                    io::Error::other(error)
                }
            })?;
        if let Some(settings) = existing {
            return Ok(settings);
        }
        if target.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let legacy = target.with_extension("json");
        let settings: Settings = Vec::<u8>::try_from(BoundedRegular(legacy.as_ref(), 64 * 1024))
            .map_err(FileCodecError::Io)
            .and_then(|bytes| {
                let bytes: &[u8] = &bytes;
                (serde_json::from_slice(bytes)).map_err(FileCodecError::Decode)
            })
            .map_err(|error| match error {
                FileCodecError::Io(error) => error,
                FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                    io::Error::other(error)
                }
            })?;
        let _ = SettingsIo::try_from(&settings);
        let mut backup = legacy.as_os_str().to_os_string();
        backup.push(".migrated");
        let _ = fs::rename(&legacy, Path::new(&backup));
        Ok(settings)
    }
}
