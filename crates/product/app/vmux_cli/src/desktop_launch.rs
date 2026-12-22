use std::path::PathBuf;

pub use freedesktop::{
    LINUX_DESKTOP_ENTRY_ID, LinuxDesktopEntrySpec, LinuxDesktopSearch, XdgDataDirs,
};
pub use win32::{
    WINDOWS_URI_REGISTRY_ROOT, WindowsDesktopSearch, WindowsRegistryEntry, WindowsUriHandlerSpec,
};

mod freedesktop;
#[cfg(test)]
mod tests;
mod win32;

pub const DEFAULT_URI_SCHEME: &str = "vmux";

pub(super) struct ValidatedText<'a>(pub(super) &'a str);

impl ValidatedText<'_> {
    pub(super) fn single_line(&self, label: &str) -> Result<String, String> {
        let trimmed = self.0.trim();
        if trimmed.is_empty() {
            return Err(format!("{label} must not be empty"));
        }
        if trimmed.chars().any(|ch| matches!(ch, '\0' | '\r' | '\n')) {
            return Err(format!("{label} must not contain control characters"));
        }
        Ok(trimmed.to_string())
    }

    pub(super) fn executable(&self) -> Result<String, String> {
        self.single_line("executable path")
    }

    pub(super) fn scheme(&self) -> Result<String, String> {
        let trimmed = self.0.trim();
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

impl UniquePathVec<'_> {
    pub(super) fn push(&mut self, path: PathBuf) {
        if !self.0.iter().any(|existing| existing == &path) {
            self.0.push(path);
        }
    }
}
