use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};

use crate::cache::BundleCache;
use crate::candidates::{ExactEmbeddedCatalog, LocaleCandidates};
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

pub(crate) struct PreferredLocale(pub(crate) Locale);

impl Default for PreferredLocale {
    fn default() -> Self {
        Self(sys_locale::get_locale().map_or_else(
            || Locale::from(DEFAULT_LOCALE),
            |tag| Locale::from(tag.as_str()),
        ))
    }
}

pub(crate) struct CatalogState {
    pub(crate) current: RwLock<Locale>,
    pub(crate) current_gen: AtomicU64,
    pub(crate) external_gen: AtomicU64,
    pub(crate) external: RwLock<HashMap<String, (u64, String)>>,
    pub(crate) cache: RwLock<BundleCache>,
}

impl Default for CatalogState {
    fn default() -> Self {
        Self {
            current: RwLock::new(PreferredLocale::default().0),
            current_gen: AtomicU64::new(0),
            external_gen: AtomicU64::new(0),
            external: RwLock::new(HashMap::new()),
            cache: RwLock::new(BundleCache::default()),
        }
    }
}

pub(crate) struct GlobalCatalog(pub(crate) &'static CatalogState);

impl Default for GlobalCatalog {
    fn default() -> Self {
        static STATE: OnceLock<CatalogState> = OnceLock::new();
        Self(STATE.get_or_init(CatalogState::default))
    }
}

impl From<&CatalogState> for Locale {
    fn from(state: &CatalogState) -> Self {
        state
            .current
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

pub(crate) struct CurrentLocaleApplied(pub(crate) ());

impl From<(&CatalogState, &Locale)> for CurrentLocaleApplied {
    fn from((state, locale): (&CatalogState, &Locale)) -> Self {
        let mut current = state
            .current
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *current != *locale {
            *current = locale.clone();
            state.current_gen.fetch_add(1, Ordering::Release);
        }
        Self(())
    }
}

pub(crate) struct ExternalCatalogGen(pub(crate) u64);

impl From<(&CatalogState, &str, &str)> for ExternalCatalogGen {
    fn from((state, tag, source): (&CatalogState, &str, &str)) -> Self {
        let mut catalogs = state
            .external
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ext_gen = state.external_gen.load(Ordering::Relaxed) + 1;
        catalogs.insert(tag.to_string(), (ext_gen, source.to_string()));
        state.external_gen.store(ext_gen, Ordering::Release);
        Self(ext_gen)
    }
}

pub(crate) struct ResolvedTag<'a>(pub(crate) Cow<'a, str>);

impl<'a> From<(&CatalogState, &'a str, u64)> for ResolvedTag<'a> {
    fn from((state, tag, ext_gen): (&CatalogState, &'a str, u64)) -> Self {
        if ext_gen == 0 && ExactEmbeddedCatalog::from(tag).0.is_some() {
            return Self(Cow::Borrowed(tag));
        }
        let candidates = Vec::<String>::from(LocaleCandidates(tag));
        if ext_gen != 0 {
            let catalogs = state
                .external
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(found) = candidates.iter().find(|key| catalogs.contains_key(*key)) {
                return Self(Cow::Owned(found.clone()));
            }
        }
        if let Some(found) = candidates
            .into_iter()
            .find(|key| ExactEmbeddedCatalog::from(key.as_str()).0.is_some())
        {
            return Self(Cow::Owned(found));
        }
        Self(Cow::Borrowed(DEFAULT_LOCALE))
    }
}
