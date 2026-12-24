use std::fs;
use std::io;

use crate::theme::preferences::SharedSettings;
use crate::theme::{BarPosition, ThemePreset};

use super::file::{MAX_SHARED_SETTINGS_BYTES, ThemeStorageFile};

pub struct ThemeStore {
    config: Option<ThemeStorageFile>,
    shared_settings: Option<ThemeStorageFile>,
}

impl Default for ThemeStore {
    fn default() -> Self {
        Self::open()
    }
}

impl ThemeStore {
    pub fn open() -> Self {
        Self {
            config: ThemeStorageFile::config(),
            shared_settings: ThemeStorageFile::shared_settings(),
        }
    }

    pub fn load() -> ThemePreset {
        let store = Self::open();
        store
            .read_explicit()
            .or_else(|| store.read_shared_settings())
            .unwrap_or_default()
    }

    pub fn load_explicit() -> Option<ThemePreset> {
        Self::open().read_explicit()
    }

    pub fn load_shared_settings() -> Option<ThemePreset> {
        Self::open().read_shared_settings()
    }

    pub fn load_bar_position() -> BarPosition {
        if let Some(value) =
            std::env::var_os("VMUX_TUI_BAR").and_then(|value| value.into_string().ok())
            && let Some(position) = BarPosition::parse(&value)
        {
            return position;
        }
        Self::open()
            .config
            .as_ref()
            .and_then(ThemeStorageFile::read_stored)
            .map(|stored| stored.bar_position)
            .unwrap_or_default()
    }

    pub fn load_sidebar_width() -> Option<u16> {
        Self::open()
            .config
            .as_ref()
            .and_then(ThemeStorageFile::read_stored)
            .and_then(|stored| stored.sidebar_width)
    }

    pub fn save(preset: ThemePreset) -> io::Result<()> {
        Self::open().config.as_ref().map_or(Ok(()), |file| {
            file.update_stored(|prefs| prefs.theme = preset.id().to_owned())
        })
    }

    pub fn save_bar_position(bar_position: BarPosition) -> io::Result<()> {
        Self::open().config.as_ref().map_or(Ok(()), |file| {
            file.update_stored(|prefs| prefs.bar_position = bar_position)
        })
    }

    pub fn save_sidebar_width(width: u16) -> io::Result<()> {
        Self::open().config.as_ref().map_or(Ok(()), |file| {
            file.update_stored(|prefs| prefs.sidebar_width = Some(width))
        })
    }

    fn read_explicit(&self) -> Option<ThemePreset> {
        if let Some(name) =
            std::env::var_os("VMUX_TUI_THEME").and_then(|value| value.into_string().ok())
            && let Some(preset) = ThemePreset::parse(&name)
        {
            return Some(preset);
        }
        self.config
            .as_ref()
            .and_then(ThemeStorageFile::read_stored)
            .and_then(|stored| ThemePreset::parse(&stored.theme))
    }

    fn read_shared_settings(&self) -> Option<ThemePreset> {
        let file = self.shared_settings.as_ref()?;
        if !fs::symlink_metadata(file.path())
            .ok()?
            .file_type()
            .is_file()
        {
            return None;
        }
        let bytes = file.read_regular_bounded(MAX_SHARED_SETTINGS_BYTES).ok()?;
        let source = std::str::from_utf8(&bytes).ok()?;
        SharedSettings::new(source).parse()
    }
}
