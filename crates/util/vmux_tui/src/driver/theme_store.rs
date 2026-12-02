use std::env;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::driver::io::TuiFs;
use crate::theme::{BarPosition, ThemePreset};

#[derive(Serialize, Deserialize)]
struct StoredPreferences {
    #[serde(default)]
    theme: String,
    #[serde(default)]
    bar_position: BarPosition,
    #[serde(default)]
    sidebar_width: Option<u16>,
}

pub struct ThemeStore;

impl ThemeStore {
    pub fn load() -> ThemePreset {
        Self::load_explicit().unwrap_or_default()
    }

    pub fn load_explicit() -> Option<ThemePreset> {
        if let Some(name) = env::var_os("VMUX_TUI_THEME").and_then(|value| value.into_string().ok())
            && let Some(preset) = ThemePreset::parse(&name)
        {
            return Some(preset);
        }
        Self::read_stored().and_then(|stored| ThemePreset::parse(&stored.theme))
    }

    pub fn load_bar_position() -> BarPosition {
        if let Some(value) = env::var_os("VMUX_TUI_BAR").and_then(|value| value.into_string().ok())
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
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| ThemePreset::default().id().to_owned());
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
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| ThemePreset::default().id().to_owned());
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
        let bytes = TuiFs::read_bytes(&path)?;
        serde_json::from_slice::<StoredPreferences>(&bytes).ok()
    }

    fn write_stored(prefs: &StoredPreferences) -> io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        let payload = serde_json::to_vec_pretty(prefs).map_err(io::Error::other)?;
        TuiFs::write_atomic_no_symlink(&path, &payload)
    }

    fn path() -> Option<PathBuf> {
        if let Some(path) = env::var_os("VMUX_CLI_TUI_CONFIG")
            && !path.is_empty()
        {
            return Some(PathBuf::from(path));
        }
        let home = env::var_os("HOME")?;
        Some(PathBuf::from(home).join(".vmux/cli/tui.json"))
    }
}
