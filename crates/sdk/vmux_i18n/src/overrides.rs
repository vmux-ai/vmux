use std::path::Path;

use crate::Locale;

#[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(not(target_arch = "wasm32"))]
    fn read_candidate(&self, candidate: &str) -> Option<String> {
        let path = self.0.join(format!("{candidate}.ftl"));
        vmux_path::BoundedFile::read_optional_regular_to_string(&path, MAX_OVERRIDE_BYTES)
            .ok()
            .flatten()
    }

    #[cfg(target_arch = "wasm32")]
    fn read_candidate(&self, _candidate: &str) -> Option<String> {
        None
    }
}
