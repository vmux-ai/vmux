use std::fs;
use std::io;

use crate::theme::preferences::{SharedSettings, StoredPreferences};
use crate::theme::{BarPosition, ThemePreset};

use super::file::{MAX_SHARED_SETTINGS_BYTES, ThemeStorageFile};

pub struct ThemeStore;

impl ThemeStore {
    pub fn load() -> ThemePreset {
        Self::load_explicit()
            .or_else(Self::load_shared_settings)
            .unwrap_or_default()
    }

    pub fn load_explicit() -> Option<ThemePreset> {
        if let Some(name) =
            std::env::var_os("VMUX_TUI_THEME").and_then(|value| value.into_string().ok())
            && let Some(preset) = ThemePreset::parse(&name)
        {
            return Some(preset);
        }
        ThemeStorageFile::read_stored().and_then(|stored| ThemePreset::parse(&stored.theme))
    }

    pub fn load_shared_settings() -> Option<ThemePreset> {
        let path = ThemeStorageFile::shared_settings_path()?;
        if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
            return None;
        }
        let bytes =
            ThemeStorageFile::read_regular_bounded(&path, MAX_SHARED_SETTINGS_BYTES).ok()?;
        let source = std::str::from_utf8(&bytes).ok()?;
        SharedSettings::new(source).parse()
    }

    pub fn load_bar_position() -> BarPosition {
        if let Some(value) =
            std::env::var_os("VMUX_TUI_BAR").and_then(|value| value.into_string().ok())
            && let Some(position) = BarPosition::parse(&value)
        {
            return position;
        }
        ThemeStorageFile::read_stored()
            .map(|stored| stored.bar_position)
            .unwrap_or_default()
    }

    pub fn load_sidebar_width() -> Option<u16> {
        ThemeStorageFile::read_stored().and_then(|stored| stored.sidebar_width)
    }

    pub fn save(preset: ThemePreset) -> io::Result<()> {
        let stored = ThemeStorageFile::read_stored_checked()?;
        let bar_position = stored
            .as_ref()
            .map(|prefs| prefs.bar_position)
            .unwrap_or_default();
        let sidebar_width = stored.and_then(|prefs| prefs.sidebar_width);
        ThemeStorageFile::write_stored(&StoredPreferences {
            theme: preset.id().to_owned(),
            bar_position,
            sidebar_width,
        })
    }

    pub fn save_bar_position(bar_position: BarPosition) -> io::Result<()> {
        let stored = ThemeStorageFile::read_stored_checked()?;
        let theme = stored
            .as_ref()
            .map(|prefs| prefs.theme.clone())
            .unwrap_or_default();
        let sidebar_width = stored.and_then(|prefs| prefs.sidebar_width);
        ThemeStorageFile::write_stored(&StoredPreferences {
            theme,
            bar_position,
            sidebar_width,
        })
    }

    pub fn save_sidebar_width(width: u16) -> io::Result<()> {
        let stored = ThemeStorageFile::read_stored_checked()?;
        let theme = stored
            .as_ref()
            .map(|prefs| prefs.theme.clone())
            .unwrap_or_default();
        let bar_position = stored
            .as_ref()
            .map(|prefs| prefs.bar_position)
            .unwrap_or_default();
        ThemeStorageFile::write_stored(&StoredPreferences {
            theme,
            bar_position,
            sidebar_width: Some(width),
        })
    }
}
