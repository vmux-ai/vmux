use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

use super::AppSettings;

pub(super) struct SettingsFile<'a>(pub(super) &'a Path);

impl SettingsFile<'_> {
    const MAX_BYTES: u64 = 4 * 1024 * 1024;

    pub(super) fn read_text(&self) -> io::Result<String> {
        vmux_path::BoundedFile::read_following_symlinks_to_string(self.0, Self::MAX_BYTES)
    }

    pub(super) fn read_with_defaults(
        &self,
        defaults: &AppSettings,
    ) -> (AppSettings, Option<PathBuf>) {
        if vmux_path::AtomicFile::ensure_parent(self.0).is_err() {
            return (defaults.clone(), None);
        }
        let settings = match self.read_text() {
            Ok(text) => match AppSettings::parse_with_defaults(&text, defaults) {
                Ok(settings) => settings,
                Err(error) => {
                    warn!(
                        "Ignoring invalid config {}: {error}; using feature defaults",
                        self.0.display()
                    );
                    defaults.clone()
                }
            },
            Err(_) => defaults.clone(),
        };
        (settings, Some(self.0.to_path_buf()))
    }

    pub(super) fn apply_locale(locale: &vmux_ui::i18n::Locale, directory: Option<&Path>) {
        if let Some(directory) = directory {
            locale.load_overrides(directory);
        }
    }
}

pub(in crate::core::runtime) struct AppSettingsPathParser<'a>(
    #[allow(dead_code)] pub(in crate::core::runtime) &'a AppSettings,
);

impl AppSettingsPathParser<'_> {
    pub(in crate::core::runtime) fn parse_path_steps(
        path: &str,
    ) -> Result<Vec<(Option<String>, Option<usize>)>, String> {
        let mut out = Vec::new();
        for raw in path.split('.') {
            if raw.is_empty() {
                return Err(format!("empty segment in path: {path}"));
            }
            let (name, mut rest) = match raw.find('[') {
                Some(open) => raw.split_at_checked(open).unwrap_or((raw, "")),
                None => (raw, ""),
            };
            if name.is_empty() {
                return Err(format!("missing field name before '[' in {raw}"));
            }
            out.push((Some(name.to_string()), None));
            while !rest.is_empty() {
                let Some(after_open) = rest.strip_prefix('[') else {
                    return Err(format!("unexpected text after ']' in {raw}: {rest}"));
                };
                let (idx_str, after_close) = after_open
                    .split_once(']')
                    .ok_or_else(|| format!("unclosed '[' in {raw}"))?;
                let idx: usize = idx_str
                    .parse()
                    .map_err(|_| format!("non-integer index '[{idx_str}]' in {raw}"))?;
                out.push((None, Some(idx)));
                rest = after_close;
            }
        }
        Ok(out)
    }
}
