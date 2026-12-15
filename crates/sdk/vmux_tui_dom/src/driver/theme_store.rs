use std::fs;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::theme::preferences::{SharedSettings, StoredPreferences};
use crate::theme::{BarPosition, ThemePreset};

const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_SHARED_SETTINGS_BYTES: u64 = 256 * 1024;
static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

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
        if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
            return None;
        }
        let bytes = Self::read_regular_bounded(&path, MAX_SHARED_SETTINGS_BYTES).ok()?;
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
        let stored = Self::read_stored_checked()?;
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
        let stored = Self::read_stored_checked()?;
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
        let stored = Self::read_stored_checked()?;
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
        Self::read_stored_checked().ok().flatten()
    }

    fn read_stored_checked() -> io::Result<Option<StoredPreferences>> {
        let Some(path) = Self::path() else {
            return Ok(None);
        };
        match Self::read_regular_bounded(&path, MAX_CONFIG_BYTES) {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                let prefs = ron::from_str::<StoredPreferences>(text)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                Ok(Some(prefs))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Self::migrate_legacy_json(&path)
            }
            Err(error) => Err(error),
        }
    }

    fn migrate_legacy_json(canonical: &Path) -> io::Result<Option<StoredPreferences>> {
        if canonical.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        let legacy = canonical.with_extension("json");
        let bytes = match Self::read_regular_bounded(&legacy, MAX_CONFIG_BYTES) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Ok(None),
        };
        let Ok(prefs) = serde_json::from_slice::<StoredPreferences>(&bytes) else {
            return Ok(None);
        };
        if Self::write_stored_at(canonical, &prefs).is_ok() {
            let mut backup = legacy.as_os_str().to_os_string();
            backup.push(".migrated");
            let _ = fs::rename(&legacy, Path::new(&backup));
        }
        Ok(Some(prefs))
    }

    fn read_regular_bounded(path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
        let meta = fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TUI config path must be a regular file",
            ));
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = options.open(path)?;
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

    fn write_stored(prefs: &StoredPreferences) -> io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        Self::write_stored_at(&path, prefs)
    }

    fn write_stored_at(path: &Path, prefs: &StoredPreferences) -> io::Result<()> {
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ron::ser::to_string_pretty(prefs, pretty).map_err(io::Error::other)?;
        text.push('\n');
        Self::write_atomic_no_symlink(path, text.as_bytes())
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
        let mut attempt = 0u32;
        let (temp, mut file) = loop {
            let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let temp = path.with_extension(format!("{}.{seq}.ron.tmp", std::process::id()));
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
        Some(PathBuf::from(home).join(".vmux/cli/tui.ron"))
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
