use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use vmux_path::BoundedRegular;

use crate::{CatalogRegistered, Locale};

#[cfg(not(target_arch = "wasm32"))]
const MAX_OVERRIDE_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) struct OverrideDir(pub(crate) ());

impl From<(&Path, &Locale)> for OverrideDir {
    fn from((dir, locale): (&Path, &Locale)) -> Self {
        #[cfg(target_arch = "wasm32")]
        let _ = (dir, locale);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let tag = locale.as_ref();
            let lang = tag.split('-').next().unwrap_or(tag);
            for (index, candidate) in [lang, tag].into_iter().enumerate() {
                if index == 1 && candidate == lang {
                    continue;
                }
                let path = dir.join(format!("{candidate}.ftl"));
                let Ok(Some(source)) =
                    Option::<String>::try_from(BoundedRegular(path.as_ref(), MAX_OVERRIDE_BYTES))
                else {
                    continue;
                };
                let target = if candidate == tag {
                    locale.clone()
                } else {
                    Locale::from(candidate)
                };
                if let Err(error) = CatalogRegistered::try_from((&target, source.as_str())) {
                    tracing::warn!(
                        "Ignoring invalid locale override {}: {error}",
                        path.display()
                    );
                }
            }
        }
        Self(())
    }
}
