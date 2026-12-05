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
        Self::load_explicit()
            .or_else(Self::load_shared_settings)
            .unwrap_or_default()
    }

    pub fn load_explicit() -> Option<ThemePreset> {
        if let Some(name) = env::var_os("VMUX_TUI_THEME").and_then(|value| value.into_string().ok())
            && let Some(preset) = ThemePreset::parse(&name)
        {
            return Some(preset);
        }
        Self::read_stored().and_then(|stored| ThemePreset::parse(&stored.theme))
    }

    pub fn load_shared_settings() -> Option<ThemePreset> {
        let path = Self::shared_settings_path()?;
        let bytes = TuiFs::read_bytes(&path)?;
        let source = std::str::from_utf8(&bytes).ok()?;
        Self::parse_shared_settings(source)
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

    fn shared_settings_path() -> Option<PathBuf> {
        if let Some(path) = env::var_os("VMUX_SETTINGS_PATH")
            && !path.is_empty()
        {
            return Some(PathBuf::from(path));
        }
        let home = env::var_os("HOME")?;
        Some(PathBuf::from(home).join(".vmux/settings.ron"))
    }

    fn parse_shared_settings(source: &str) -> Option<ThemePreset> {
        let terminal_block = Self::extract_balanced(source, "terminal:", '(', ')');
        let preset = terminal_block.and_then(|block| {
            let target = Self::extract_ron_string(block, "default_theme:").unwrap_or("default");
            let themes = Self::extract_balanced(block, "themes:", '[', ']')?;
            Self::extract_theme_scheme(themes, target)
                .or_else(|| Self::extract_theme_scheme(themes, "default"))
                .or_else(|| Self::extract_ron_string(themes, "color_scheme:"))
                .and_then(ThemePreset::parse)
        });
        let mode = Self::extract_balanced(source, "appearance:", '(', ')')
            .and_then(|block| Self::extract_ron_ident(block, "mode:"));
        match (preset, mode) {
            (Some(p), Some("light")) => Some(p.for_scheme(true)),
            (Some(p), Some("dark")) => Some(p.for_scheme(false)),
            (Some(p), _) => Some(p),
            (None, Some("light")) => Some(ThemePreset::default().for_scheme(true)),
            (None, Some("dark")) => Some(ThemePreset::default().for_scheme(false)),
            (None, _) => None,
        }
    }

    fn extract_theme_scheme<'a>(themes: &'a str, target_name: &str) -> Option<&'a str> {
        let mut cursor = themes;
        while let Some(open) = cursor.find('(') {
            let entry = Self::take_balanced(&cursor[open..], '(', ')')?;
            if Self::extract_ron_string(entry, "name:") == Some(target_name)
                && let Some(scheme) = Self::extract_ron_string(entry, "color_scheme:")
            {
                return Some(scheme);
            }
            cursor = &cursor[open + entry.len()..];
        }
        None
    }

    fn extract_balanced<'a>(
        source: &'a str,
        key: &str,
        open: char,
        close: char,
    ) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source[idx + key.len()..].trim_start();
        if !rest.starts_with(open) {
            return None;
        }
        Self::take_balanced(rest, open, close)
    }

    fn take_balanced(source: &str, open: char, close: char) -> Option<&str> {
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        for (idx, ch) in source.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            if ch == '"' {
                in_string = true;
            } else if ch == open {
                depth += 1;
            } else if ch == close {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&source[..idx + ch.len_utf8()]);
                }
            }
        }
        None
    }

    fn extract_ron_string<'a>(source: &'a str, key: &str) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source[idx + key.len()..].trim_start();
        let after_quote = rest.strip_prefix('"')?;
        let end = after_quote.find('"')?;
        Some(&after_quote[..end])
    }

    fn extract_ron_ident<'a>(source: &'a str, key: &str) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source[idx + key.len()..]
            .trim_start()
            .trim_start_matches('"');
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .unwrap_or(rest.len());
        let token = &rest[..end];
        (!token.is_empty()).then_some(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_settings_resolves_default_theme_and_appearance_mode() {
        let ron = r#"(
            terminal: (
                default_theme: "work",
                themes: [
                    (name: "default", color_scheme: "tokyo-night"),
                    (name: "work", color_scheme: "nord", font_size: 12.0),
                ],
            ),
        )"#;
        assert_eq!(
            ThemeStore::parse_shared_settings(ron),
            Some(ThemePreset::Nord)
        );
        let light = r#"(
            appearance: (mode: light),
            terminal: (themes: [(name: "default", color_scheme: "catppuccin-mocha")]),
        )"#;
        assert_eq!(
            ThemeStore::parse_shared_settings(light),
            Some(ThemePreset::CatppuccinLatte)
        );
        let fallback_light = "(appearance: (mode: light))";
        assert_eq!(
            ThemeStore::parse_shared_settings(fallback_light),
            Some(ThemePreset::CatppuccinLatte)
        );
        assert_eq!(ThemeStore::parse_shared_settings("()"), None);
    }
}
