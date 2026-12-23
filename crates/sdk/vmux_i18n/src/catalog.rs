use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};

use crate::cache::BundleCache;
use crate::candidates::LocaleCandidates;
use crate::{DEFAULT_LOCALE, Locale};

pub(crate) const EMBEDDED_CATALOGS: &[(&str, &str)] = &[
    ("ar", include_str!("../locales/ar.ftl")),
    ("de", include_str!("../locales/de.ftl")),
    ("en-US", include_str!("../locales/en-US.ftl")),
    ("es", include_str!("../locales/es.ftl")),
    ("fr", include_str!("../locales/fr.ftl")),
    ("it", include_str!("../locales/it.ftl")),
    ("ja", include_str!("../locales/ja.ftl")),
    ("ko", include_str!("../locales/ko.ftl")),
    ("nl", include_str!("../locales/nl.ftl")),
    ("pl", include_str!("../locales/pl.ftl")),
    ("pt-BR", include_str!("../locales/pt-BR.ftl")),
    ("ru", include_str!("../locales/ru.ftl")),
    ("uk", include_str!("../locales/uk.ftl")),
    ("zh-Hans", include_str!("../locales/zh-Hans.ftl")),
    ("zh-Hant", include_str!("../locales/zh-Hant.ftl")),
];

pub(crate) struct CatalogState {
    current: RwLock<Locale>,
    current_gen: AtomicU64,
    external_gen: AtomicU64,
    external: RwLock<HashMap<String, (u64, String)>>,
    cache: RwLock<BundleCache>,
}

impl CatalogState {
    pub(crate) fn global() -> &'static Self {
        static STATE: OnceLock<CatalogState> = OnceLock::new();
        STATE.get_or_init(|| Self {
            current: RwLock::new(Self::preferred()),
            current_gen: AtomicU64::new(0),
            external_gen: AtomicU64::new(0),
            external: RwLock::new(HashMap::new()),
            cache: RwLock::new(BundleCache::default()),
        })
    }

    pub(crate) fn with_cache_read<R>(&self, f: impl FnOnce(&BundleCache) -> R) -> R {
        let guard = self
            .cache
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&guard)
    }

    pub(crate) fn with_cache_write<R>(&self, f: impl FnOnce(&mut BundleCache) -> R) -> R {
        let mut guard = self
            .cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }

    pub(crate) fn preferred() -> Locale {
        sys_locale::get_locale().map_or_else(
            || Locale::from(DEFAULT_LOCALE),
            |tag| Locale::from(tag.as_str()),
        )
    }

    pub(crate) fn current(&self) -> Locale {
        self.current
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn make_current(&self, locale: &Locale) {
        let mut current = self
            .current
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *current != *locale {
            *current = locale.clone();
            self.current_gen.fetch_add(1, Ordering::Release);
        }
    }

    pub(crate) fn generations(&self) -> (u64, u64) {
        (
            self.current_gen.load(Ordering::Acquire),
            self.external_gen.load(Ordering::Acquire),
        )
    }

    pub(crate) fn external_gen(&self) -> u64 {
        self.external_gen.load(Ordering::Acquire)
    }

    pub(crate) fn external_entry(&self, tag: &str) -> Option<(u64, String)> {
        self.external
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(tag)
            .cloned()
    }

    pub(crate) fn insert_external(&self, tag: &str, source: &str) -> u64 {
        let mut catalogs = self
            .external
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ext_gen = self.external_gen.load(Ordering::Relaxed) + 1;
        catalogs.insert(tag.to_string(), (ext_gen, source.to_string()));
        self.external_gen.store(ext_gen, Ordering::Release);
        ext_gen
    }

    pub(crate) fn resolve_tag<'a>(&self, tag: &'a str, ext_gen: u64) -> Cow<'a, str> {
        if ext_gen == 0 && LocaleCandidates(tag).exact_embedded().is_some() {
            return Cow::Borrowed(tag);
        }
        let candidates = LocaleCandidates(tag).list();
        if ext_gen != 0 {
            let catalogs = self
                .external
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(found) = candidates.iter().find(|key| catalogs.contains_key(*key)) {
                return Cow::Owned(found.clone());
            }
        }
        if let Some(found) = candidates
            .into_iter()
            .find(|key| LocaleCandidates(key).exact_embedded().is_some())
        {
            return Cow::Owned(found);
        }
        Cow::Borrowed(DEFAULT_LOCALE)
    }
}
