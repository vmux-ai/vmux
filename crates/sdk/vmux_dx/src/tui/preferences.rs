use std::io;
use std::path::PathBuf;

use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use vmux_path::{AtomicFile, BoundedFile};

use crate::environment::Environment;
use crate::tui_theme::{BarPosition, ThemePreset};

const MAX_CONFIG_BYTES: u64 = 64 * 1024;

#[derive(Default, Serialize, Deserialize)]
struct StoredDxPreferences {
    #[serde(default)]
    theme: String,
    #[serde(default)]
    bar_position: BarPosition,
    #[serde(default)]
    sidebar_width: Option<u16>,
}

pub(super) struct DxThemePrefs<'a>(&'a Environment);

impl<'a> DxThemePrefs<'a> {
    pub(super) fn new(env: &'a Environment) -> Self {
        Self(env)
    }

    pub(super) fn load(self) -> ThemePreset {
        if let Some(name) = self.0.get("VMUX_TUI_THEME").and_then(|v| v.to_str())
            && let Some(preset) = ThemePreset::parse(name)
        {
            return preset;
        }
        Option::<PathBuf>::from(self)
            .and_then(|path| {
                BoundedFile::read_optional_regular_to_string(path, MAX_CONFIG_BYTES).ok()
            })
            .flatten()
            .and_then(|text| ron::from_str::<StoredDxPreferences>(&text).ok())
            .and_then(|stored| ThemePreset::parse(&stored.theme))
            .unwrap_or_default()
    }
}

pub(super) struct SavedDxThemePrefs;

impl TryFrom<(DxThemePrefs<'_>, ThemePreset)> for SavedDxThemePrefs {
    type Error = io::Error;

    fn try_from((prefs_ref, preset): (DxThemePrefs<'_>, ThemePreset)) -> io::Result<Self> {
        let Some(path) = Option::<PathBuf>::from(prefs_ref) else {
            return Ok(Self);
        };
        let mut prefs = BoundedFile::read_optional_regular_to_string(&path, MAX_CONFIG_BYTES)
            .ok()
            .flatten()
            .and_then(|text| ron::from_str::<StoredDxPreferences>(&text).ok())
            .unwrap_or_default();
        prefs.theme = preset.id().to_owned();
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ser::to_string_pretty(&prefs, pretty).map_err(io::Error::other)?;
        text.push('\n');
        AtomicFile::write(path, text.as_bytes())?;
        Ok(Self)
    }
}

impl From<DxThemePrefs<'_>> for Option<PathBuf> {
    fn from(prefs: DxThemePrefs<'_>) -> Self {
        if let Some(path) = prefs
            .0
            .get("VMUX_CLI_TUI_CONFIG")
            .filter(|value| !value.is_empty())
        {
            return Some(PathBuf::from(path));
        }
        prefs
            .0
            .get("HOME")
            .filter(|value| !value.is_empty())
            .map(|home| PathBuf::from(home).join(".vmux/cli/tui.ron"))
    }
}
