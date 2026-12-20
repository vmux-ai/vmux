use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::Locale;

const MAX_OVERRIDE_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) struct OverrideDir<'a>(pub(crate) &'a Path);

impl OverrideDir<'_> {
    pub(crate) fn load(&self, locale: &Locale) {
        let tag = locale.as_str();
        let lang = tag.split('-').next().unwrap_or(tag);
        let candidates = [lang, tag];
        for (index, candidate) in candidates.into_iter().enumerate() {
            if index == 1 && candidate == lang {
                continue;
            }
            let Some(source) = self.read_candidate(candidate) else {
                continue;
            };
            let target = if candidate == tag {
                locale.clone()
            } else {
                Locale::from(candidate)
            };
            if let Err(error) = target.register_catalog(&source) {
                let path = self.0.join(format!("{candidate}.ftl"));
                tracing::warn!(
                    "Ignoring invalid locale override {}: {error}",
                    path.display()
                );
            }
        }
    }

    fn read_candidate(&self, candidate: &str) -> Option<String> {
        let path = self.0.join(format!("{candidate}.ftl"));
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink()
            || !meta.file_type().is_file()
            || meta.len() > MAX_OVERRIDE_BYTES
        {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(&path).ok()?;
        let opened = file.metadata().ok()?;
        if !opened.file_type().is_file() || opened.len() > MAX_OVERRIDE_BYTES {
            return None;
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        if file
            .take(MAX_OVERRIDE_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() as u64 > MAX_OVERRIDE_BYTES
        {
            return None;
        }
        String::from_utf8(bytes).ok()
    }
}
