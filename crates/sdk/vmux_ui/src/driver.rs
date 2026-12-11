use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use unic_langid::LanguageIdentifier;

use crate::i18n::{DEFAULT_LOCALE, Locale, LocaleCandidates, TranslationValue};

type BundleCacheEntry = (u64, u64, FluentBundle<FluentResource>);

pub(crate) struct LocaleCatalog;

impl LocaleCatalog {
    #[cfg(feature = "product")]
    pub(crate) const EMBEDDED_CATALOGS: &'static [(&'static str, &'static str)] = &[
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

    #[cfg(not(feature = "product"))]
    pub(crate) const EMBEDDED_CATALOGS: &'static [(&'static str, &'static str)] = &[];

    fn current_slot() -> &'static RwLock<Locale> {
        static CURRENT_LOCALE: OnceLock<RwLock<Locale>> = OnceLock::new();
        CURRENT_LOCALE.get_or_init(|| RwLock::new(Self::preferred()))
    }

    fn current_generation_slot() -> &'static AtomicU64 {
        static CURRENT_GENERATION: AtomicU64 = AtomicU64::new(0);
        &CURRENT_GENERATION
    }

    fn external_generation_slot() -> &'static AtomicU64 {
        static EXTERNAL_GENERATION: AtomicU64 = AtomicU64::new(0);
        &EXTERNAL_GENERATION
    }

    fn with_cached_current<R>(f: impl FnOnce(&mut Option<(u64, u64, String)>) -> R) -> R {
        thread_local! {
            static CACHED_CURRENT: RefCell<Option<(u64, u64, String)>> = const { RefCell::new(None) };
        }
        CACHED_CURRENT.with_borrow_mut(f)
    }

    fn with_bundles<R>(f: impl FnOnce(&mut HashMap<String, BundleCacheEntry>) -> R) -> R {
        thread_local! {
            static BUNDLES: RefCell<HashMap<String, BundleCacheEntry>> = RefCell::new(HashMap::new());
        }
        BUNDLES.with_borrow_mut(f)
    }

    fn external_catalogs() -> &'static RwLock<HashMap<String, (u64, String)>> {
        static EXTERNAL_CATALOGS: OnceLock<RwLock<HashMap<String, (u64, String)>>> =
            OnceLock::new();
        EXTERNAL_CATALOGS.get_or_init(|| RwLock::new(HashMap::new()))
    }

    fn format_embedded_default(id: &str, args: Option<&FluentArgs<'_>>) -> Option<String> {
        let source = Self::embedded_source(DEFAULT_LOCALE)?;
        thread_local! {
            static EMBEDDED_DEFAULT: RefCell<Option<FluentBundle<FluentResource>>> =
                const { RefCell::new(None) };
        }
        EMBEDDED_DEFAULT.with_borrow_mut(|slot| {
            let bundle = slot.get_or_insert_with(|| {
                Self::bundle_from_source(DEFAULT_LOCALE, source).unwrap_or_else(|error| {
                    panic!("invalid {DEFAULT_LOCALE} Fluent catalog: {error}")
                })
            });
            let pattern = bundle.get_message(id)?.value()?;
            let mut errors = Vec::new();
            let value = bundle.format_pattern(pattern, args, &mut errors);
            errors.is_empty().then(|| value.into_owned())
        })
    }

    pub(crate) fn preferred() -> Locale {
        sys_locale::get_locale().map_or_else(
            || Locale::from(DEFAULT_LOCALE),
            |tag| Locale::from(tag.as_str()),
        )
    }

    pub(crate) fn current() -> Locale {
        Self::current_slot()
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn make_current(locale: &Locale) {
        let mut current = Self::current_slot()
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *current != *locale {
            *current = locale.clone();
            Self::current_generation_slot().fetch_add(1, Ordering::Release);
        }
    }

    pub(crate) fn embedded_source(tag: &str) -> Option<&'static str> {
        Self::EMBEDDED_CATALOGS
            .iter()
            .find_map(|&(candidate, source)| (candidate == tag).then_some(source))
    }

    pub(crate) fn name(tag: &str) -> &str {
        Self::embedded_source(tag)
            .and_then(|source| {
                source
                    .lines()
                    .find_map(|line| line.strip_prefix("locale-name = "))
            })
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(tag)
    }

    pub(crate) fn humanize(id: &str) -> String {
        let mut value = id
            .split(['_', '-'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(first) = value.chars().next() {
            value.replace_range(
                ..first.len_utf8(),
                &first.to_uppercase().collect::<String>(),
            );
        }
        value
    }

    pub(crate) fn translate_current(id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
        let cur_gen = Self::current_generation_slot().load(Ordering::Acquire);
        let ext_gen = Self::external_generation_slot().load(Ordering::Acquire);
        Self::with_cached_current(|cached| {
            let needs_refresh = cached
                .as_ref()
                .is_none_or(|(c, e, _)| *c != cur_gen || *e != ext_gen);
            if needs_refresh {
                let current = Self::current();
                let resolved = Self::resolve_tag(current.as_str(), ext_gen).into_owned();
                *cached = Some((cur_gen, ext_gen, resolved));
            }
            let tag = cached.as_ref().map(|(_, _, tag)| tag.as_str()).unwrap();
            Self::format_fallback(tag, id, args, ext_gen)
        })
    }

    pub(crate) fn translate_with(
        locale: &Locale,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
    ) -> String {
        let ext_gen = Self::external_generation_slot().load(Ordering::Acquire);
        let tag = Self::resolve_tag(locale.as_str(), ext_gen);
        Self::format_fallback(tag.as_ref(), id, args, ext_gen)
    }

    fn format_fallback(
        tag: &str,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
        ext_gen: u64,
    ) -> String {
        let fluent_args = (!args.is_empty()).then(|| {
            let mut map = FluentArgs::with_capacity(args.len());
            for (name, value) in args {
                match value {
                    TranslationValue::String(v) => map.set(*name, *v),
                    TranslationValue::Number(v) => map.set(*name, *v),
                }
            }
            map
        });
        Self::format_tag(tag, id, fluent_args.as_ref(), ext_gen)
            .or_else(|| {
                (tag != DEFAULT_LOCALE)
                    .then(|| Self::format_tag(DEFAULT_LOCALE, id, fluent_args.as_ref(), ext_gen))
                    .flatten()
            })
            .or_else(|| {
                (ext_gen != 0)
                    .then(|| Self::format_embedded_default(id, fluent_args.as_ref()))
                    .flatten()
            })
            .unwrap_or_else(|| id.to_string())
    }

    pub(crate) fn load_overrides(locale: &Locale, dir: &Path) {
        let tag = locale.as_str();
        let lang = tag.split('-').next().unwrap_or(tag);
        let candidates = [lang, tag];
        for (index, candidate) in candidates.into_iter().enumerate() {
            if index == 1 && candidate == lang {
                continue;
            }
            let path = dir.join(format!("{candidate}.ftl"));
            const MAX_OVERRIDE_BYTES: u64 = 2 * 1024 * 1024;
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink()
                || !meta.file_type().is_file()
                || meta.len() > MAX_OVERRIDE_BYTES
            {
                continue;
            }
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let Ok(file) = options.open(&path) else {
                continue;
            };
            let Ok(opened) = file.metadata() else {
                continue;
            };
            if !opened.file_type().is_file() || opened.len() > MAX_OVERRIDE_BYTES {
                continue;
            }
            let mut bytes = Vec::with_capacity(opened.len() as usize);
            if file
                .take(MAX_OVERRIDE_BYTES + 1)
                .read_to_end(&mut bytes)
                .is_err()
                || bytes.len() as u64 > MAX_OVERRIDE_BYTES
            {
                continue;
            }
            let Ok(source) = String::from_utf8(bytes) else {
                continue;
            };
            let target = if candidate == tag {
                locale.clone()
            } else {
                Locale::from(candidate)
            };
            if let Err(error) = Self::register_catalog(target.as_str(), &source) {
                tracing::warn!(
                    "Ignoring invalid locale override {}: {error}",
                    path.display()
                );
            }
        }
    }

    pub(crate) fn register_catalog(tag: &str, source: &str) -> Result<(), String> {
        let bundle = Self::bundle_with_override(tag, source)?;
        let ext_gen = {
            let mut catalogs = Self::external_catalogs()
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let ext_gen = Self::external_generation_slot().load(Ordering::Relaxed) + 1;
            catalogs.insert(tag.to_string(), (ext_gen, source.to_string()));
            Self::external_generation_slot().store(ext_gen, Ordering::Release);
            ext_gen
        };
        Self::with_bundles(|bundles| {
            bundles.insert(tag.to_string(), (ext_gen, ext_gen, bundle));
        });
        Ok(())
    }

    fn resolve_tag(tag: &str, ext_gen: u64) -> Cow<'_, str> {
        if ext_gen == 0 && Self::embedded_source(tag).is_some() {
            return Cow::Borrowed(tag);
        }
        let candidates = LocaleCandidates(tag).list();
        if ext_gen != 0 {
            let catalogs = Self::external_catalogs()
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(found) = candidates.iter().find(|key| catalogs.contains_key(*key)) {
                return Cow::Owned(found.clone());
            }
        }
        if let Some(found) = candidates
            .into_iter()
            .find(|key| Self::embedded_source(key).is_some())
        {
            return Cow::Owned(found);
        }
        Cow::Borrowed(DEFAULT_LOCALE)
    }

    fn external_catalog_entry(tag: &str) -> Option<(u64, String)> {
        Self::external_catalogs()
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(tag)
            .cloned()
    }

    fn format_tag(
        tag: &str,
        id: &str,
        args: Option<&FluentArgs<'_>>,
        ext_gen: u64,
    ) -> Option<String> {
        Self::with_bundles(|bundles| {
            let needs_check = bundles
                .get(tag)
                .is_none_or(|(cached_gen, _, _)| *cached_gen != ext_gen);
            if needs_check {
                let external = (ext_gen != 0)
                    .then(|| Self::external_catalog_entry(tag))
                    .flatten();
                let entry_rev = external.as_ref().map_or(0, |(rev, _)| *rev);
                let reuse_existing = bundles
                    .get_mut(tag)
                    .filter(|(_, cached_rev, _)| *cached_rev == entry_rev)
                    .map(|(cached_gen, _, _)| *cached_gen = ext_gen)
                    .is_some();
                if !reuse_existing {
                    let bundle = match external.as_ref() {
                        Some((_, source)) => Self::bundle_with_override(tag, source)
                            .unwrap_or_else(|error| {
                                panic!("invalid {tag} Fluent catalog: {error}")
                            }),
                        None => Self::bundle(tag),
                    };
                    bundles.insert(tag.to_string(), (ext_gen, entry_rev, bundle));
                }
            }
            let (_, _, bundle) = bundles.get(tag)?;
            let pattern = bundle.get_message(id)?.value()?;
            let mut errors = Vec::new();
            let value = bundle.format_pattern(pattern, args, &mut errors);
            errors.is_empty().then(|| value.into_owned())
        })
    }

    pub(crate) fn bundle(tag: &str) -> FluentBundle<FluentResource> {
        if Self::external_generation_slot().load(Ordering::Acquire) != 0
            && let Some((_, source)) = Self::external_catalog_entry(tag)
        {
            return Self::bundle_with_override(tag, &source)
                .unwrap_or_else(|error| panic!("invalid {tag} Fluent catalog: {error}"));
        }
        let source = Self::embedded_for_candidates(tag)
            .or_else(|| Self::embedded_source(DEFAULT_LOCALE))
            .unwrap_or_default();
        Self::bundle_from_source(tag, source)
            .unwrap_or_else(|error| panic!("invalid {tag} Fluent catalog: {error}"))
    }

    fn embedded_for_candidates(tag: &str) -> Option<&'static str> {
        LocaleCandidates(tag)
            .list()
            .into_iter()
            .find_map(|candidate| Self::embedded_source(&candidate))
    }

    fn bundle_with_override(
        tag: &str,
        override_source: &str,
    ) -> Result<FluentBundle<FluentResource>, String> {
        let override_resource = FluentResource::try_new(override_source.to_string())
            .map_err(|(_, errors)| format!("{errors:?}"))?;
        let identifier = LanguageIdentifier::from_str(tag).expect("normalized locale");
        let mut bundle = FluentBundle::new(vec![identifier]);
        if let Some(base_source) = Self::embedded_for_candidates(tag)
            && let Ok(base_resource) = FluentResource::try_new(base_source.to_string())
        {
            let _ = bundle.add_resource(base_resource);
        }
        bundle.add_resource_overriding(override_resource);
        Ok(bundle)
    }

    fn bundle_from_source(tag: &str, source: &str) -> Result<FluentBundle<FluentResource>, String> {
        let identifier = LanguageIdentifier::from_str(tag).expect("normalized locale");
        let resource = FluentResource::try_new(source.to_string())
            .map_err(|(_, errors)| format!("{errors:?}"))?;
        let mut bundle = FluentBundle::new(vec![identifier]);
        bundle
            .add_resource(resource)
            .map_err(|e| format!("{e:?}"))?;
        Ok(bundle)
    }
}

pub struct Platform;

impl Platform {
    #[cfg(target_arch = "wasm32")]
    pub fn now() -> i64 {
        js_sys::Date::now() as i64
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn now() -> i64 {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        elapsed.map_or(0, |d| d.as_millis() as i64)
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn sleep(ms: u32) {
        gloo_timers::future::TimeoutFuture::new(ms).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn sleep(ms: u32) {
        tokio::time::sleep(Duration::from_millis(u64::from(ms))).await;
    }

    #[cfg(target_arch = "wasm32")]
    pub fn random_index(len: usize) -> usize {
        let pick = (js_sys::Math::random() * len as f64) as usize;
        pick.checked_rem(len).unwrap_or(0)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn random_index(len: usize) -> usize {
        (Self::now() as usize).checked_rem(len).unwrap_or(0)
    }
}

#[cfg(all(test, feature = "product"))]
mod locale_resolution_tests {
    use super::LocaleCatalog;

    #[test]
    fn resolves_chinese_and_portuguese_regional_tags_to_bundled_catalogs() {
        assert_eq!(LocaleCatalog::resolve_tag("zh-CN", 0), "zh-Hans");
        assert_eq!(LocaleCatalog::resolve_tag("zh-SG", 0), "zh-Hans");
        assert_eq!(LocaleCatalog::resolve_tag("zh-Hans-CN", 0), "zh-Hans");
        assert_eq!(LocaleCatalog::resolve_tag("zh", 0), "zh-Hans");
        assert_eq!(LocaleCatalog::resolve_tag("zh-TW", 0), "zh-Hant");
        assert_eq!(LocaleCatalog::resolve_tag("zh-HK", 0), "zh-Hant");
        assert_eq!(LocaleCatalog::resolve_tag("zh-MO", 0), "zh-Hant");
        assert_eq!(LocaleCatalog::resolve_tag("zh-Hant-TW", 0), "zh-Hant");
        assert_eq!(LocaleCatalog::resolve_tag("pt", 0), "pt-BR");
        assert_eq!(LocaleCatalog::resolve_tag("pt-PT", 0), "pt-BR");
    }
}
