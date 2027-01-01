use std::io;
use std::path::PathBuf;

use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use vmux_path::{AtomicPublication, BoundedRegular};

use crate::environment::{EnvVar, Environment};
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

pub(super) struct DxThemePrefs<'a>(pub(super) &'a Environment);

impl From<DxThemePrefs<'_>> for ThemePreset {
    fn from(prefs: DxThemePrefs<'_>) -> Self {
        if let Some(name) = EnvVar::from((&prefs.0, "VMUX_TUI_THEME"))
            .0
            .and_then(|v| v.to_str())
            && let Ok(preset) = name.parse::<Self>()
        {
            return preset;
        }
        Option::<PathBuf>::from(prefs)
            .and_then(|path| {
                Option::<String>::try_from(BoundedRegular(path.as_ref(), MAX_CONFIG_BYTES)).ok()
            })
            .flatten()
            .and_then(|text| ron::from_str::<StoredDxPreferences>(&text).ok())
            .and_then(|stored| stored.theme.parse::<Self>().ok())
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
        let mut prefs = Option::<String>::try_from(BoundedRegular(path.as_ref(), MAX_CONFIG_BYTES))
            .ok()
            .flatten()
            .and_then(|text| ron::from_str::<StoredDxPreferences>(&text).ok())
            .unwrap_or_default();
        prefs.theme = preset.as_ref().to_owned();
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ser::to_string_pretty(&prefs, pretty).map_err(io::Error::other)?;
        text.push('\n');
        AtomicPublication::from((path.as_ref(), text.as_bytes())).result?;
        Ok(Self)
    }
}

impl From<DxThemePrefs<'_>> for Option<PathBuf> {
    fn from(prefs: DxThemePrefs<'_>) -> Self {
        if let Some(path) = EnvVar::from((&prefs.0, "VMUX_CLI_TUI_CONFIG"))
            .0
            .filter(|value| !value.is_empty())
        {
            return Some(PathBuf::from(path));
        }
        EnvVar::from((&prefs.0, "HOME"))
            .0
            .filter(|value| !value.is_empty())
            .map(|home| PathBuf::from(home).join(".vmux/cli/tui.ron"))
    }
}
