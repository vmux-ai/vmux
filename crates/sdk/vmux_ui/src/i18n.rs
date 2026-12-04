use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use unic_langid::{CharacterDirection, LanguageIdentifier};

pub const DEFAULT_LOCALE: &str = "en-US";

pub fn translate(id: &str) -> String {
    Locale::translate_current(id, &[])
}

pub fn translate_with(id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
    Locale::translate_current(id, args)
}

pub fn translate_humanized(id: &str) -> String {
    let translated = translate(id);
    if translated != id {
        return translated;
    }
    Locale::humanize(id)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Locale(String);

impl Locale {
    const EMBEDDED_CATALOGS: &'static [(&'static str, &'static str)] = &[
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

    fn with_current<R>(f: impl FnOnce(&mut (Locale, Option<String>)) -> R) -> R {
        thread_local! {
            static CURRENT: RefCell<(Locale, Option<String>)> =
                RefCell::new((Locale::preferred(), None));
        }
        CURRENT.with_borrow_mut(f)
    }

    fn with_bundles<R>(
        f: impl FnOnce(&mut HashMap<String, FluentBundle<FluentResource>>) -> R,
    ) -> R {
        thread_local! {
            static BUNDLES: RefCell<HashMap<String, FluentBundle<FluentResource>>> =
                RefCell::new(HashMap::new());
        }
        BUNDLES.with_borrow_mut(f)
    }

    fn with_external<R>(f: impl FnOnce(&mut HashMap<String, String>) -> R) -> R {
        thread_local! {
            static EXTERNAL: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
        }
        EXTERNAL.with_borrow_mut(f)
    }

    pub fn preferred() -> Self {
        sys_locale::get_locale()
            .map_or_else(|| Self::from(DEFAULT_LOCALE), |t| Self::from(t.as_str()))
    }

    pub fn requested(override_locale: Option<&str>) -> Self {
        match override_locale.map(str::trim) {
            None | Some("" | "system" | "auto" | "device") => Self::preferred(),
            Some(tag) => Self::from(tag),
        }
    }

    pub fn current() -> Self {
        Self::with_current(|(current, _)| current.clone())
    }

    pub fn available() -> impl Iterator<Item = Self> {
        Self::EMBEDDED_CATALOGS
            .iter()
            .map(|(tag, _)| Self::from(*tag))
    }

    pub fn make_current(&self) {
        Self::with_current(|(current, cached)| {
            if *current != *self {
                *current = self.clone();
                *cached = None;
            }
        });
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    pub fn direction(&self) -> CharacterDirection {
        self.identifier()
            .map_or(CharacterDirection::LTR, |id| id.character_direction())
    }

    pub fn name(&self) -> &str {
        self.embedded_source()
            .and_then(|s| {
                s.lines()
                    .find_map(|line| line.strip_prefix("locale-name = "))
            })
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.0)
    }

    pub fn translate(&self, id: &str) -> String {
        self.translate_with(id, &[])
    }

    pub fn translate_humanized(&self, id: &str) -> String {
        let translated = self.translate(id);
        if translated != id {
            translated
        } else {
            Self::humanize(id)
        }
    }

    fn humanize(id: &str) -> String {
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

    fn translate_current(id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
        Self::with_current(|(current, cached)| {
            let tag = cached.get_or_insert_with(|| current.resolve_tag().into_owned());
            Self::format_fallback(tag.as_str(), id, args)
        })
    }

    pub fn translate_with(&self, id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
        Self::format_fallback(self.resolve_tag().as_ref(), id, args)
    }

    fn format_fallback(tag: &str, id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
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
        Self::format_tag(tag, id, fluent_args.as_ref())
            .or_else(|| {
                (tag != DEFAULT_LOCALE)
                    .then(|| Self::format_tag(DEFAULT_LOCALE, id, fluent_args.as_ref()))
                    .flatten()
            })
            .unwrap_or_else(|| id.to_string())
    }

    pub fn register_catalog(&self, source: &str) -> Result<(), String> {
        let bundle = self.bundle_from_source(source)?;
        Self::with_external(|catalogs| catalogs.insert(self.0.clone(), source.to_string()));
        Self::with_bundles(|bundles| bundles.insert(self.0.clone(), bundle));
        Self::with_current(|(_, cached)| *cached = None);
        Ok(())
    }

    fn default_locale() -> Self {
        Self(DEFAULT_LOCALE.to_string())
    }

    fn resolve_tag(&self) -> Cow<'_, str> {
        let has_external = Self::with_external(|catalogs| !catalogs.is_empty());
        if !has_external && self.embedded_source().is_some() {
            return Cow::Borrowed(self.0.as_str());
        }
        let Some(identifier) = self.identifier() else {
            return Cow::Borrowed(DEFAULT_LOCALE);
        };
        let exact = identifier.to_string();
        let language = identifier.language.as_str();
        if has_external && Self::with_external(|c| c.contains_key(&exact)) {
            return Cow::Owned(exact);
        }
        if has_external && Self::with_external(|c| c.contains_key(language)) {
            return Cow::Owned(language.to_string());
        }
        if Self::embedded_source_for(&exact).is_some() {
            return Cow::Owned(exact);
        }
        if Self::embedded_source_for(language).is_some() {
            return Cow::Owned(language.to_string());
        }
        Cow::Borrowed(DEFAULT_LOCALE)
    }

    fn identifier(&self) -> Option<LanguageIdentifier> {
        LanguageIdentifier::from_str(&self.0).ok()
    }

    fn embedded_source(&self) -> Option<&'static str> {
        Self::embedded_source_for(&self.0)
    }

    fn embedded_source_for(tag: &str) -> Option<&'static str> {
        Self::EMBEDDED_CATALOGS
            .iter()
            .find_map(|&(candidate, source)| (candidate == tag).then_some(source))
    }

    fn format_tag(tag: &str, id: &str, args: Option<&FluentArgs<'_>>) -> Option<String> {
        Self::with_bundles(|bundles| {
            let bundle = match bundles.get(tag) {
                Some(bundle) => bundle,
                None => bundles
                    .entry(tag.to_string())
                    .or_insert_with(|| Self(tag.to_string()).bundle()),
            };
            let pattern = bundle.get_message(id)?.value()?;
            let mut errors = Vec::new();
            let value = bundle.format_pattern(pattern, args, &mut errors);
            errors.is_empty().then(|| value.into_owned())
        })
    }

    fn bundle(&self) -> FluentBundle<FluentResource> {
        let source = Self::with_external(|catalogs| catalogs.get(&self.0).cloned())
            .or_else(|| self.embedded_source().map(str::to_string))
            .unwrap_or_else(|| {
                Self::embedded_source_for(DEFAULT_LOCALE)
                    .unwrap()
                    .to_string()
            });
        self.bundle_from_source(&source)
            .unwrap_or_else(|error| panic!("invalid {self} Fluent catalog: {error}"))
    }

    fn bundle_from_source(&self, source: &str) -> Result<FluentBundle<FluentResource>, String> {
        let identifier = self.identifier().expect("normalized locale must parse");
        let resource = FluentResource::try_new(source.to_string())
            .map_err(|(_, errors)| format!("{errors:?}"))?;
        let mut bundle = FluentBundle::new(vec![identifier]);
        bundle
            .add_resource(resource)
            .map_err(|e| format!("{e:?}"))?;
        Ok(bundle)
    }
}

impl From<&str> for Locale {
    fn from(tag: &str) -> Self {
        let tag = tag
            .split(['.', '@'])
            .next()
            .unwrap_or(tag)
            .replace('_', "-");
        let Ok(identifier) = LanguageIdentifier::from_str(&tag) else {
            return Self::default_locale();
        };
        Self(identifier.to_string())
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TranslationValue<'a> {
    String(&'a str),
    Number(i64),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn bundled_catalogs_parse_and_have_identical_message_ids() {
        let message_ids = |source: &'static str| -> BTreeSet<&'static str> {
            source
                .lines()
                .filter(|line| {
                    !line.chars().next().is_some_and(char::is_whitespace) && !line.starts_with('#')
                })
                .filter_map(|line| line.split_once('=').map(|(id, _)| id.trim()))
                .collect()
        };
        let english = Locale::default_locale().embedded_source().unwrap();
        let disk_locales: BTreeSet<String> =
            std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales"))
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "ftl"))
                .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
                .collect();
        let embedded_locales: BTreeSet<String> = Locale::EMBEDDED_CATALOGS
            .iter()
            .map(|(locale, _)| (*locale).to_string())
            .collect();
        assert_eq!(disk_locales, embedded_locales);
        for &(locale, source) in Locale::EMBEDDED_CATALOGS {
            Locale::from(locale).bundle();
            assert_eq!(
                message_ids(english),
                message_ids(source),
                "message IDs differ for {locale}"
            );
        }
    }

    #[test]
    fn bundled_locales_expose_native_names() {
        for locale in Locale::available() {
            assert_ne!(
                locale.name(),
                locale.as_str(),
                "missing autonym for {locale}"
            );
        }
        assert_eq!(Locale::from("en-US").name(), "English (US)");
        assert_eq!(Locale::from("ja").name(), "日本語");
        assert_eq!(Locale::from("fr").name(), "français");
        assert_eq!(Locale::from("ar").name(), "العربية");
    }

    #[test]
    fn resolves_region_variants_to_language_catalog() {
        assert_eq!(Locale::from("ja-JP").translate("common-open"), "開く");
        assert_eq!(Locale::from("en-GB").translate("common-open"), "Open");
    }

    #[test]
    fn missing_dynamic_labels_are_humanized() {
        let english = Locale::from("en-US");

        assert_eq!(
            english.translate_humanized("session-stage-in-progress"),
            "In progress"
        );
        assert_eq!(english.translate_humanized("in_progress"), "In progress");
        assert_eq!(english.translate_humanized("needs-review"), "Needs review");
    }

    #[test]
    fn falls_back_to_english_for_unknown_locale_and_missing_message() {
        assert_eq!(Locale::from("zz-ZZ").translate("common-open"), "Open");
        Locale::from("de")
            .register_catalog("common-open = Öffnen")
            .unwrap();
        assert_eq!(Locale::from("de").translate("common-close"), "Close");
    }

    #[test]
    fn formats_variables_and_plurals() {
        let visible = |value: String| value.replace(['\u{2068}', '\u{2069}'], "");
        assert_eq!(
            visible(
                Locale::from("en-US")
                    .translate_with("common-items", &[("count", TranslationValue::Number(2))],)
            ),
            "2 items"
        );
        assert_eq!(
            visible(
                Locale::from("ja")
                    .translate_with("common-items", &[("count", TranslationValue::Number(2))],)
            ),
            "2 件"
        );
    }

    #[test]
    fn reports_script_direction() {
        assert_eq!(Locale::from("en-US").direction(), CharacterDirection::LTR);
        assert_eq!(Locale::from("ar").direction(), CharacterDirection::RTL);
    }

    #[test]
    fn registered_catalog_overrides_english_and_keeps_fallback() {
        Locale::from("fr")
            .register_catalog("common-open = Ouvrir")
            .unwrap();
        assert_eq!(Locale::from("fr-FR").translate("common-open"), "Ouvrir");
        assert_eq!(Locale::from("fr-FR").translate("common-close"), "Close");
    }

    #[test]
    fn current_locale_translation_invalidates_cache_on_switch_and_registration() {
        let previous = Locale::current();
        Locale::from("sv-SE").make_current();
        assert_eq!(translate("common-open"), "Open");
        Locale::from("sv")
            .register_catalog("common-open = Öppna")
            .unwrap();
        assert_eq!(translate("common-open"), "Öppna");
        assert_eq!(translate("common-close"), "Close");
        Locale::from("en-US").make_current();
        assert_eq!(translate("common-open"), "Open");
        previous.make_current();
    }
}
