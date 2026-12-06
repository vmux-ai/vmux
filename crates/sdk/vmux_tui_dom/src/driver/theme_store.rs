use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::theme::preferences::{SharedSettings, StoredPreferences};
use crate::theme::{BarPosition, ThemePreset};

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
        Self::read_stored().and_then(|stored| ThemePreset::parse(&stored.theme))
    }

    pub fn load_shared_settings() -> Option<ThemePreset> {
        let path = Self::shared_settings_path()?;
        let bytes = fs::read(&path).ok()?;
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
        Self::read_stored()
            .map(|stored| stored.bar_position)
            .unwrap_or_default()
    }

    pub fn load_sidebar_width() -> Option<u16> {
        Self::read_stored().and_then(|stored| stored.sidebar_width)
    }

    pub fn save(preset: ThemePreset) -> io::Result<()> {
        let stored = Self::read_stored();
        let bar_position = stored
            .as_ref()
            .map(|prefs| prefs.bar_position)
            .unwrap_or_default();
        let sidebar_width = stored.and_then(|prefs| prefs.sidebar_width);
        Self::write_stored(&StoredPreferences {
            theme: preset.id().to_owned(),
            bar_position,
            sidebar_width,
        })
    }

    pub fn save_bar_position(bar_position: BarPosition) -> io::Result<()> {
        let stored = Self::read_stored();
        let theme = stored
            .as_ref()
            .map(|prefs| prefs.theme.clone())
            .unwrap_or_default();
        let sidebar_width = stored.and_then(|prefs| prefs.sidebar_width);
        Self::write_stored(&StoredPreferences {
            theme,
            bar_position,
            sidebar_width,
        })
    }

    pub fn save_sidebar_width(width: u16) -> io::Result<()> {
        let stored = Self::read_stored();
        let theme = stored
            .as_ref()
            .map(|prefs| prefs.theme.clone())
            .unwrap_or_default();
        let bar_position = stored
            .as_ref()
            .map(|prefs| prefs.bar_position)
            .unwrap_or_default();
        Self::write_stored(&StoredPreferences {
            theme,
            bar_position,
            sidebar_width: Some(width),
        })
    }

    fn read_stored() -> Option<StoredPreferences> {
        let path = Self::path()?;
        let bytes = fs::read(&path).ok()?;
        serde_json::from_slice::<StoredPreferences>(&bytes).ok()
    }

    fn write_stored(prefs: &StoredPreferences) -> io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        let payload = serde_json::to_vec_pretty(prefs).map_err(io::Error::other)?;
        Self::write_atomic_no_symlink(&path, &payload)
    }

    fn write_atomic_no_symlink(path: &Path, payload: &[u8]) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            if fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(io::Error::other(
                    "TUI config directory must not be a symlink",
                ));
            }
            fs::create_dir_all(parent)?;
        }
        if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(io::Error::other("TUI config file must not be a symlink"));
        }
        let temp = path.with_extension(format!("{}.json.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        if let Err(error) = file.write_all(payload) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        drop(file);
        if let Err(error) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        Ok(())
    }

    fn path() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("VMUX_CLI_TUI_CONFIG")
            && !path.is_empty()
        {
            return Some(PathBuf::from(path));
        }
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join(".vmux/cli/tui.json"))
    }

    fn shared_settings_path() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("VMUX_SETTINGS_PATH")
            && !path.is_empty()
        {
            return Some(PathBuf::from(path));
        }
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join(".vmux/settings.ron"))
    }
}
