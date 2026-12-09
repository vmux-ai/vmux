use std::fs::OpenOptions;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use tracing::warn;
use vmux_ui::i18n::Locale;

use crate::core::runtime::{AppSettings, AppearanceSettings};

pub(crate) struct SettingsFileIo;

impl SettingsFileIo {
    const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;

    pub(crate) fn read_text(path: &Path) -> io::Result<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        let file = options.open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "settings path must be a regular file",
            ));
        }
        if opened.len() > Self::MAX_SETTINGS_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "settings file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(Self::MAX_SETTINGS_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_SETTINGS_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "settings file exceeds size limit",
            ));
        }
        String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn read_and_path(
        defaults: &AppSettings,
        path: PathBuf,
    ) -> (AppSettings, Option<PathBuf>) {
        let parent_ready = path
            .parent()
            .is_some_and(|parent| std::fs::create_dir_all(parent).is_ok());
        if parent_ready {
            let settings = match Self::read_text(&path) {
                Ok(text) => match AppSettings::parse_with_defaults(&text, defaults) {
                    Ok(settings) => settings,
                    Err(error) => {
                        warn!(
                            "Ignoring invalid config {}: {error}; using feature defaults",
                            path.display()
                        );
                        defaults.clone()
                    }
                },
                Err(_) => defaults.clone(),
            };
            (settings, Some(path))
        } else {
            (defaults.clone(), None)
        }
    }

    pub(crate) fn read_appearance() -> AppearanceSettings {
        let path = vmux_ecs::profile::ProfilePaths::current().settings();
        Self::read_text(&path).map_or_else(
            |_| AppearanceSettings::default(),
            |source| AppearanceSettings::parse_ron(&source),
        )
    }

    pub(crate) fn load_locale(locale: &Locale, directory: Option<&Path>) {
        if let Some(directory) = directory {
            locale.load_overrides(directory);
        }
    }
}
