#[cfg(feature = "theme")]
use std::ffi::OsString;
#[cfg(feature = "theme")]
use std::fs;
#[cfg(feature = "theme")]
use std::io::{self, Read, Write};
#[cfg(feature = "theme")]
use std::path::{Path, PathBuf};
#[cfg(feature = "theme")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "theme")]
use crate::platform::{Host, TuiDomPlatform};
#[cfg(feature = "theme")]
use crate::theme::preferences::StoredPreferences;

#[cfg_attr(feature = "dom", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TuiDomEnvConfig {
    #[cfg(feature = "theme")]
    pub(crate) home: Option<OsString>,
    #[cfg(feature = "theme")]
    pub(crate) cli_tui_config: Option<PathBuf>,
    #[cfg(feature = "theme")]
    pub(crate) settings_path: Option<PathBuf>,
    #[cfg(feature = "theme")]
    pub(crate) tui_bar: Option<String>,
    #[cfg(feature = "theme")]
    pub(crate) tui_theme: Option<String>,
    #[cfg(feature = "dom")]
    pub(crate) colorterm: Option<String>,
    #[cfg(feature = "dom")]
    pub(crate) term: Option<String>,
}

pub(crate) struct ProcessTuiDomEnv;

impl From<ProcessTuiDomEnv> for TuiDomEnvConfig {
    fn from(_: ProcessTuiDomEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in std::env::vars_os() {
            let Some(name) = key.to_str() else {
                continue;
            };
            match name {
                #[cfg(feature = "theme")]
                "HOME" => config.home = Some(value),
                #[cfg(feature = "theme")]
                "VMUX_CLI_TUI_CONFIG" if !value.is_empty() => {
                    config.cli_tui_config = Some(PathBuf::from(value));
                }
                #[cfg(feature = "theme")]
                "VMUX_SETTINGS_PATH" if !value.is_empty() => {
                    config.settings_path = Some(PathBuf::from(value));
                }
                #[cfg(feature = "theme")]
                "VMUX_TUI_BAR" => config.tui_bar = value.into_string().ok(),
                #[cfg(feature = "theme")]
                "VMUX_TUI_THEME" => config.tui_theme = value.into_string().ok(),
                #[cfg(feature = "dom")]
                "COLORTERM" => config.colorterm = value.into_string().ok(),
                #[cfg(feature = "dom")]
                "TERM" => config.term = value.into_string().ok(),
                _ => {}
            }
        }
        config
    }
}

#[cfg(feature = "theme")]
pub(super) const MAX_CONFIG_BYTES: u64 = 64 * 1024;
#[cfg(feature = "theme")]
pub(super) const MAX_SHARED_SETTINGS_BYTES: u64 = 256 * 1024;
#[cfg(feature = "theme")]
static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "theme")]
pub(super) struct ThemeStorageFile(PathBuf);

#[cfg(feature = "theme")]
impl ThemeStorageFile {
    pub(super) fn config(env: &TuiDomEnvConfig) -> Option<Self> {
        if let Some(path) = &env.cli_tui_config {
            return Some(Self(path.clone()));
        }
        let home = env.home.as_ref()?;
        Some(Self(PathBuf::from(home).join(".vmux/cli/tui.ron")))
    }

    pub(super) fn shared_settings(env: &TuiDomEnvConfig) -> Option<Self> {
        if let Some(path) = &env.settings_path {
            return Some(Self(path.clone()));
        }
        let home = env.home.as_ref()?;
        Some(Self(PathBuf::from(home).join(".vmux/settings.ron")))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    pub(super) fn read_stored(&self) -> Option<StoredPreferences> {
        self.read_stored_checked().ok().flatten()
    }

    pub(super) fn read_stored_checked(&self) -> io::Result<Option<StoredPreferences>> {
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

    pub(super) fn write_stored(&self, prefs: &StoredPreferences) -> io::Result<()> {
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut text = ron::ser::to_string_pretty(prefs, pretty).map_err(io::Error::other)?;
        text.push('\n');
        BoundedConfigFile(&self.0).write_atomic(text.as_bytes())
    }

    pub(super) fn update_stored(
        &self,
        update: impl FnOnce(&mut StoredPreferences),
    ) -> io::Result<()> {
        let mut prefs = self.read_stored_checked()?.unwrap_or_default();
        update(&mut prefs);
        self.write_stored(&prefs)
    }

    pub(super) fn read_regular_bounded(&self, max_bytes: u64) -> io::Result<Vec<u8>> {
        BoundedConfigFile(&self.0).read_bounded(max_bytes)
    }

    fn migrate_legacy_json(&self) -> io::Result<Option<StoredPreferences>> {
        if self.0.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        let legacy = self.0.with_extension("json");
        let bytes = match BoundedConfigFile(&legacy).read_bounded(MAX_CONFIG_BYTES) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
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

#[cfg(feature = "theme")]
struct BoundedConfigFile<'a>(&'a Path);

#[cfg(feature = "theme")]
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
