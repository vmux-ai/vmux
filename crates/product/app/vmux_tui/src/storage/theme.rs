use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::str;

use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use vmux_path::AtomicFile;
use vmux_ui::tui::theme::{BarPosition, ThemePreset};

use crate::platform::{ProcessTuiEnv, RegularReadFlags, TuiEnvConfig};

const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_SHARED_SETTINGS_BYTES: u64 = 256 * 1024;

#[derive(Clone, Default, Serialize, Deserialize)]
struct StoredPreferences {
    #[serde(default)]
    theme: String,
    #[serde(default)]
    bar_position: BarPosition,
    #[serde(default)]
    sidebar_width: Option<u16>,
}

impl TryFrom<StoredPreferences> for String {
    type Error = io::Error;

    fn try_from(prefs: StoredPreferences) -> io::Result<Self> {
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ser::to_string_pretty(&prefs, pretty).map_err(io::Error::other)?;
        text.push('\n');
        Ok(text)
    }
}

impl TryFrom<&Path> for StoredPreferences {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        match Vec::<u8>::try_from(BoundedConfigFile {
            path,
            max_bytes: MAX_CONFIG_BYTES,
        }) {
            Ok(bytes) => {
                let text = str::from_utf8(&bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                ron::from_str::<Self>(text)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if path.extension().and_then(|ext| ext.to_str()) != Some("ron") {
                    return Ok(Self::default());
                }
                let legacy = path.with_extension("json");
                let Ok(bytes) = Vec::<u8>::try_from(BoundedConfigFile {
                    path: &legacy,
                    max_bytes: MAX_CONFIG_BYTES,
                }) else {
                    return Ok(Self::default());
                };
                let Ok(prefs) = serde_json::from_slice::<Self>(&bytes) else {
                    return Ok(Self::default());
                };
                if let Ok(text) = String::try_from(prefs.clone())
                    && <()>::try_from(ThemeStorageFile {
                        path,
                        payload: text.as_bytes(),
                    })
                    .is_ok()
                {
                    let mut backup = legacy.as_os_str().to_os_string();
                    backup.push(".migrated");
                    let _ = fs::rename(&legacy, Path::new(&backup));
                }
                Ok(prefs)
            }
            Err(error) => Err(error),
        }
    }
}

pub struct ThemeStore {
    config: Option<PathBuf>,
    shared_settings: Option<PathBuf>,
    tui_bar: Option<String>,
    tui_theme: Option<String>,
    pending_sidebar_width: Option<u16>,
    pending_theme: Option<ThemePreset>,
    pending_bar_position: Option<BarPosition>,
}

impl Default for ThemeStore {
    fn default() -> Self {
        let env = TuiEnvConfig::from(ProcessTuiEnv);
        let config = env.cli_tui_config.or_else(|| {
            env.home
                .as_ref()
                .map(|home| PathBuf::from(home).join(".vmux/cli/tui.ron"))
        });
        let shared_settings = env.settings_path.or_else(|| {
            env.home
                .as_ref()
                .map(|home| PathBuf::from(home).join(".vmux/settings.ron"))
        });
        Self {
            config,
            shared_settings,
            tui_bar: env.tui_bar,
            tui_theme: env.tui_theme,
            pending_sidebar_width: None,
            pending_theme: None,
            pending_bar_position: None,
        }
    }
}

impl From<u16> for ThemeStore {
    fn from(width: u16) -> Self {
        Self {
            pending_sidebar_width: Some(width),
            ..Self::default()
        }
    }
}

impl From<ThemePreset> for ThemeStore {
    fn from(preset: ThemePreset) -> Self {
        Self {
            pending_theme: Some(preset),
            ..Self::default()
        }
    }
}

impl From<BarPosition> for ThemeStore {
    fn from(bar_position: BarPosition) -> Self {
        Self {
            pending_bar_position: Some(bar_position),
            ..Self::default()
        }
    }
}

impl From<ThemeStore> for ThemePreset {
    fn from(store: ThemeStore) -> Self {
        if let Some(name) = store.tui_theme.as_deref()
            && let Ok(preset) = name.parse::<Self>()
        {
            return preset;
        }
        if let Some(path) = store.config.as_deref()
            && let Ok(stored) = StoredPreferences::try_from(path)
            && let Ok(preset) = stored.theme.parse::<Self>()
        {
            return preset;
        }
        store
            .shared_settings
            .as_deref()
            .and_then(|path| {
                if !fs::symlink_metadata(path).ok()?.file_type().is_file() {
                    return None;
                }
                let bytes = Vec::<u8>::try_from(BoundedConfigFile {
                    path,
                    max_bytes: MAX_SHARED_SETTINGS_BYTES,
                })
                .ok()?;
                let source = str::from_utf8(&bytes).ok()?;
                Option::<Self>::from(SharedSettings(source))
            })
            .unwrap_or_default()
    }
}

impl TryFrom<ThemeStore> for () {
    type Error = io::Error;

    fn try_from(store: ThemeStore) -> io::Result<()> {
        let Some(path) = store.config else {
            return Ok(());
        };
        if store.pending_sidebar_width.is_none()
            && store.pending_theme.is_none()
            && store.pending_bar_position.is_none()
        {
            return Ok(());
        }
        let mut prefs = StoredPreferences::try_from(path.as_path())?;
        if let Some(width) = store.pending_sidebar_width {
            prefs.sidebar_width = Some(width);
        }
        if let Some(preset) = store.pending_theme {
            prefs.theme = preset.as_ref().to_owned();
        }
        if let Some(bar_position) = store.pending_bar_position {
            prefs.bar_position = bar_position;
        }
        let text = String::try_from(prefs)?;
        <()>::try_from(ThemeStorageFile {
            path: path.as_path(),
            payload: text.as_bytes(),
        })
    }
}

impl From<ThemeStore> for Option<ThemePreset> {
    fn from(store: ThemeStore) -> Self {
        if let Some(name) = store.tui_theme.as_deref()
            && let Ok(preset) = name.parse::<ThemePreset>()
        {
            return Some(preset);
        }
        let path = store.config.as_deref()?;
        let stored = StoredPreferences::try_from(path).ok()?;
        stored.theme.parse::<ThemePreset>().ok()
    }
}

impl From<ThemeStore> for BarPosition {
    fn from(store: ThemeStore) -> Self {
        if let Some(value) = store.tui_bar.as_deref()
            && let Ok(position) = value.parse::<Self>()
        {
            return position;
        }
        store
            .config
            .as_deref()
            .and_then(|path| StoredPreferences::try_from(path).ok())
            .map(|stored| stored.bar_position)
            .unwrap_or_default()
    }
}

impl From<ThemeStore> for Option<u16> {
    fn from(store: ThemeStore) -> Self {
        store
            .config
            .as_deref()
            .and_then(|path| StoredPreferences::try_from(path).ok())
            .and_then(|stored| stored.sidebar_width)
    }
}

struct ThemeStorageFile<'a> {
    path: &'a Path,
    payload: &'a [u8],
}

impl TryFrom<ThemeStorageFile<'_>> for () {
    type Error = io::Error;

    fn try_from(write: ThemeStorageFile<'_>) -> io::Result<()> {
        if let Some(parent) = write.path.parent() {
            if fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(io::Error::other(
                    "TUI config directory must not be a symlink",
                ));
            }
            fs::create_dir_all(parent)?;
        }
        if fs::symlink_metadata(write.path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(io::Error::other("TUI config file must not be a symlink"));
        }
        let mut attempt = 0u32;
        let (temp, mut file) = loop {
            let seq = AtomicFile::next_temp_sequence();
            let temp = write
                .path
                .with_extension(format!("{}.{seq}.ron.tmp", process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Ok(file) => break (temp, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 16 => {
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        };
        if let Err(error) = file.write_all(write.payload).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        drop(file);
        if let Err(error) = fs::rename(&temp, write.path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        Ok(())
    }
}

struct BoundedConfigFile<'a> {
    path: &'a Path,
    max_bytes: u64,
}

impl TryFrom<BoundedConfigFile<'_>> for Vec<u8> {
    type Error = io::Error;

    fn try_from(file_spec: BoundedConfigFile<'_>) -> io::Result<Self> {
        let meta = fs::symlink_metadata(file_spec.path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TUI config path must be a regular file",
            ));
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        let _ = RegularReadFlags::from(&mut options);
        let file = options.open(file_spec.path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TUI config path must be a regular file",
            ));
        }
        let mut bytes = Self::new();
        file.take(file_spec.max_bytes + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > file_spec.max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "TUI config file exceeds size limit",
            ));
        }
        Ok(bytes)
    }
}

struct SharedSettings<'a>(&'a str);

impl<'a> From<SharedSettings<'a>> for Option<ThemePreset> {
    fn from(settings: SharedSettings<'a>) -> Self {
        let take_balanced = |source: &'a str, open: char, close: char| -> Option<&'a str> {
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
                        return source.get(..idx + ch.len_utf8());
                    }
                }
            }
            None
        };
        let extract_balanced =
            |source: &'a str, key: &str, open: char, close: char| -> Option<&'a str> {
                let idx = source.find(key)?;
                let rest = source.get(idx + key.len()..)?.trim_start();
                if !rest.starts_with(open) {
                    return None;
                }
                take_balanced(rest, open, close)
            };
        let extract_ron_string = |source: &'a str, key: &str| -> Option<&'a str> {
            let idx = source.find(key)?;
            let rest = source.get(idx + key.len()..)?.trim_start();
            let after_quote = rest.strip_prefix('"')?;
            let (value, _) = after_quote.split_once('"')?;
            Some(value)
        };
        let extract_theme_scheme = |themes: &'a str, target_name: &str| -> Option<&'a str> {
            let mut cursor = themes;
            while let Some(open) = cursor.find('(') {
                let entry = take_balanced(cursor.get(open..)?, '(', ')')?;
                if extract_ron_string(entry, "name:") == Some(target_name)
                    && let Some(scheme) = extract_ron_string(entry, "color_scheme:")
                {
                    return Some(scheme);
                }
                cursor = cursor.get(open + entry.len()..).unwrap_or_default();
            }
            None
        };
        let preset = extract_balanced(settings.0, "terminal:", '(', ')').and_then(|block| {
            let target = extract_ron_string(block, "default_theme:").unwrap_or("default");
            let themes = extract_balanced(block, "themes:", '[', ']')?;
            extract_theme_scheme(themes, target)
                .or_else(|| extract_theme_scheme(themes, "default"))
                .or_else(|| extract_ron_string(themes, "color_scheme:"))
                .and_then(|value| value.parse::<ThemePreset>().ok())
        });
        let mode = extract_balanced(settings.0, "appearance:", '(', ')').and_then(|block| {
            let idx = block.find("mode:")?;
            let rest = block
                .get(idx + "mode:".len()..)?
                .trim_start()
                .trim_start_matches('"');
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                .unwrap_or(rest.len());
            let token = rest.get(..end)?;
            (!token.is_empty()).then_some(token)
        });
        match (preset, mode) {
            (Some(p), Some("light")) => Some(ThemePreset::from((p, true))),
            (Some(p), Some("dark")) => Some(ThemePreset::from((p, false))),
            (Some(p), _) => Some(p),
            (None, Some("light")) => Some(ThemePreset::from((ThemePreset::default(), true))),
            (None, Some("dark")) => Some(ThemePreset::from((ThemePreset::default(), false))),
            (None, _) => None,
        }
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
            Option::<ThemePreset>::from(SharedSettings(ron)),
            Some(ThemePreset::Nord)
        );
        let light = r#"(
            appearance: (mode: light),
            terminal: (themes: [(name: "default", color_scheme: "catppuccin-mocha")]),
        )"#;
        assert_eq!(
            Option::<ThemePreset>::from(SharedSettings(light)),
            Some(ThemePreset::CatppuccinLatte)
        );
        let fallback_light = "(appearance: (mode: light))";
        assert_eq!(
            Option::<ThemePreset>::from(SharedSettings(fallback_light)),
            Some(ThemePreset::GithubLight)
        );
        assert_eq!(Option::<ThemePreset>::from(SharedSettings("()")), None);
    }
}
