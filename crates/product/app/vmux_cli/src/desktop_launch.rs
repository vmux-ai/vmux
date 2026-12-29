use std::path::PathBuf;

pub use freedesktop::{
    LINUX_DESKTOP_ENTRY_ID, LinuxDesktopEntrySpec, LinuxDesktopSearch, XdgDataDirs,
    XdgDesktopEntryQuery,
};
pub use win32::{
    WINDOWS_URI_REGISTRY_ROOT, WindowsDesktopSearch, WindowsRegistryEntry, WindowsUriHandlerSpec,
};

mod freedesktop;
#[cfg(test)]
mod tests;
mod win32;

pub const DEFAULT_URI_SCHEME: &str = "vmux";

pub(super) struct ValidatedSingleLine<'a>(pub(super) &'a str, pub(super) &'a str);

impl TryFrom<ValidatedSingleLine<'_>> for String {
    type Error = String;

    fn try_from(ValidatedSingleLine(raw, label): ValidatedSingleLine<'_>) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(format!("{label} must not be empty"));
        }
        if trimmed.chars().any(|ch| matches!(ch, '\0' | '\r' | '\n')) {
            return Err(format!("{label} must not contain control characters"));
        }
        Ok(trimmed.to_string())
    }
}

pub(super) struct ValidatedUriScheme<'a>(pub(super) &'a str);

impl TryFrom<ValidatedUriScheme<'_>> for String {
    type Error = String;

    fn try_from(ValidatedUriScheme(raw): ValidatedUriScheme<'_>) -> Result<Self, String> {
        let trimmed = raw.trim();
        let mut chars = trimmed.chars();
        let Some(first) = chars.next() else {
            return Err("URI scheme must not be empty".to_string());
        };
        if !first.is_ascii_alphabetic()
            || !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
        {
            return Err(format!("invalid URI scheme: {trimmed}"));
        }
        Ok(trimmed.to_ascii_lowercase())
    }
}

pub(super) struct UniquePathVec<'a>(pub(super) &'a mut Vec<PathBuf>);

impl Extend<PathBuf> for UniquePathVec<'_> {
    fn extend<T: IntoIterator<Item = PathBuf>>(&mut self, iter: T) {
        for path in iter {
            if !self.0.iter().any(|existing| existing == &path) {
                self.0.push(path);
            }
        }
    }
}
