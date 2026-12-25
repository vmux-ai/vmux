use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use vmux_tui_dom::theme::{BarPosition, ThemePreset};

use crate::platform::{Host, ProcessTuiEnv, TuiEnvConfig, TuiPlatform};

const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_SHARED_SETTINGS_BYTES: u64 = 256 * 1024;
static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Default, Serialize, Deserialize)]
struct StoredPreferences {
    #[serde(default)]
    theme: String,
    #[serde(default)]
    bar_position: BarPosition,
    #[serde(default)]
    sidebar_width: Option<u16>,
}

pub struct ThemeStore {
    config: Option<ThemeStorageFile>,
    shared_settings: Option<ThemeStorageFile>,
    tui_bar: Option<String>,
    tui_theme: Option<String>,
}

impl Default for ThemeStore {
    fn default() -> Self {
        Self::open()
    }
}

impl ThemeStore {
    pub fn open() -> Self {
        let env = TuiEnvConfig::from(ProcessTuiEnv);
        Self {
            config: ThemeStorageFile::config(&env),
            shared_settings: ThemeStorageFile::shared_settings(&env),
            tui_bar: env.tui_bar,
            tui_theme: env.tui_theme,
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
        let store = Self::open();
        if let Some(value) = store.tui_bar.as_deref()
            && let Some(position) = BarPosition::parse(value)
        {
            return position;
        }
        store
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
        if let Some(name) = self.tui_theme.as_deref()
            && let Some(preset) = ThemePreset::parse(name)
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

struct ThemeStorageFile(PathBuf);

impl ThemeStorageFile {
    fn config(env: &TuiEnvConfig) -> Option<Self> {
        if let Some(path) = &env.cli_tui_config {
            return Some(Self(path.clone()));
        }
        let home = env.home.as_ref()?;
        Some(Self(PathBuf::from(home).join(".vmux/cli/tui.ron")))
    }

    fn shared_settings(env: &TuiEnvConfig) -> Option<Self> {
        if let Some(path) = &env.settings_path {
            return Some(Self(path.clone()));
        }
        let home = env.home.as_ref()?;
        Some(Self(PathBuf::from(home).join(".vmux/settings.ron")))
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn read_stored(&self) -> Option<StoredPreferences> {
        self.read_stored_checked().ok().flatten()
    }

    fn read_stored_checked(&self) -> io::Result<Option<StoredPreferences>> {
        match BoundedConfigFile(&self.0).read_bounded(MAX_CONFIG_BYTES) {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                let prefs = ron::from_str::<StoredPreferences>(text)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                Ok(Some(prefs))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => self.migrate_legacy_json(),
            Err(error) => Err(error),
        }
    }

    fn write_stored(&self, prefs: &StoredPreferences) -> io::Result<()> {
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ron::ser::to_string_pretty(prefs, pretty).map_err(io::Error::other)?;
        text.push('\n');
        BoundedConfigFile(&self.0).write_atomic(text.as_bytes())
    }

    fn update_stored(&self, update: impl FnOnce(&mut StoredPreferences)) -> io::Result<()> {
        let mut prefs = self.read_stored_checked()?.unwrap_or_default();
        update(&mut prefs);
        self.write_stored(&prefs)
    }

    fn read_regular_bounded(&self, max_bytes: u64) -> io::Result<Vec<u8>> {
        BoundedConfigFile(&self.0).read_bounded(max_bytes)
    }

    fn migrate_legacy_json(&self) -> io::Result<Option<StoredPreferences>> {
        if self.0.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        let legacy = self.0.with_extension("json");
        let bytes = match BoundedConfigFile(&legacy).read_bounded(MAX_CONFIG_BYTES) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(None),
        };
        let Ok(prefs) = serde_json::from_slice::<StoredPreferences>(&bytes) else {
            return Ok(None);
        };
        if self.write_stored(&prefs).is_ok() {
            let mut backup = legacy.as_os_str().to_os_string();
            backup.push(".migrated");
            let _ = fs::rename(&legacy, Path::new(&backup));
        }
        Ok(Some(prefs))
    }
}

struct BoundedConfigFile<'a>(&'a Path);

impl BoundedConfigFile<'_> {
    fn read_bounded(&self, max_bytes: u64) -> io::Result<Vec<u8>> {
        let meta = fs::symlink_metadata(self.0)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TUI config path must be a regular file",
            ));
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        Host::apply_regular_read_flags(&mut options);
        let file = options.open(self.0)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TUI config path must be a regular file",
            ));
        }
        let mut bytes = Vec::new();
        file.take(max_bytes + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "TUI config file exceeds size limit",
            ));
        }
        Ok(bytes)
    }

    fn write_atomic(&self, payload: &[u8]) -> io::Result<()> {
        if let Some(parent) = self.0.parent() {
            if fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(io::Error::other(
                    "TUI config directory must not be a symlink",
                ));
            }
            fs::create_dir_all(parent)?;
        }
        if fs::symlink_metadata(self.0).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(io::Error::other("TUI config file must not be a symlink"));
        }
        let mut attempt = 0u32;
        let (temp, mut file) = loop {
            let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let temp = self
                .0
                .with_extension(format!("{}.{seq}.ron.tmp", std::process::id()));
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
        if let Err(error) = file.write_all(payload).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        drop(file);
        if let Err(error) = fs::rename(&temp, self.0) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        Ok(())
    }
}

struct SharedSettings<'a>(&'a str);

impl<'a> SharedSettings<'a> {
    fn new(source: &'a str) -> Self {
        Self(source)
    }

    fn parse(&self) -> Option<ThemePreset> {
        let terminal_block = Self::extract_balanced(self.0, "terminal:", '(', ')');
        let preset = terminal_block.and_then(|block| {
            let target = Self::extract_ron_string(block, "default_theme:").unwrap_or("default");
            let themes = Self::extract_balanced(block, "themes:", '[', ']')?;
            Self::extract_theme_scheme(themes, target)
                .or_else(|| Self::extract_theme_scheme(themes, "default"))
                .or_else(|| Self::extract_ron_string(themes, "color_scheme:"))
                .and_then(ThemePreset::parse)
        });
        let mode = Self::extract_balanced(self.0, "appearance:", '(', ')')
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

    fn extract_theme_scheme(themes: &'a str, target_name: &str) -> Option<&'a str> {
        let mut cursor = themes;
        while let Some(open) = cursor.find('(') {
            let entry = Self::take_balanced(cursor.get(open..)?, '(', ')')?;
            if Self::extract_ron_string(entry, "name:") == Some(target_name)
                && let Some(scheme) = Self::extract_ron_string(entry, "color_scheme:")
            {
                return Some(scheme);
            }
            cursor = cursor.get(open + entry.len()..).unwrap_or_default();
        }
        None
    }

    fn extract_balanced(source: &'a str, key: &str, open: char, close: char) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source.get(idx + key.len()..)?.trim_start();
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
                    return source.get(..idx + ch.len_utf8());
                }
            }
        }
        None
    }

    fn extract_ron_string(source: &'a str, key: &str) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source.get(idx + key.len()..)?.trim_start();
        let after_quote = rest.strip_prefix('"')?;
        let (value, _) = after_quote.split_once('"')?;
        Some(value)
    }

    fn extract_ron_ident(source: &'a str, key: &str) -> Option<&'a str> {
        let idx = source.find(key)?;
        let rest = source
            .get(idx + key.len()..)?
            .trim_start()
            .trim_start_matches('"');
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .unwrap_or(rest.len());
        let token = rest.get(..end)?;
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
        assert_eq!(SharedSettings::new(ron).parse(), Some(ThemePreset::Nord));
        let light = r#"(
            appearance: (mode: light),
            terminal: (themes: [(name: "default", color_scheme: "catppuccin-mocha")]),
        )"#;
        assert_eq!(
            SharedSettings::new(light).parse(),
            Some(ThemePreset::CatppuccinLatte)
        );
        let fallback_light = "(appearance: (mode: light))";
        assert_eq!(
            SharedSettings::new(fallback_light).parse(),
            Some(ThemePreset::GithubLight)
        );
        assert_eq!(SharedSettings::new("()").parse(), None);
    }
}
