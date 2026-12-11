use fluent_bundle::{FluentBundle, FluentResource};
use std::fmt;
use std::path::Path;
use std::str::FromStr;
use unic_langid::{CharacterDirection, LanguageIdentifier};

use crate::driver::LocaleCatalog;

pub const DEFAULT_LOCALE: &str = "en-US";

pub fn translate(id: &str) -> String {
    LocaleCatalog::translate_current(id, &[])
}

pub fn translate_with(id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
    LocaleCatalog::translate_current(id, args)
}

pub fn translate_humanized(id: &str) -> String {
    let translated = translate(id);
    if translated != id {
        return translated;
    }
    LocaleCatalog::humanize(id)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Locale(String);

impl Locale {
    pub fn preferred() -> Self {
        LocaleCatalog::preferred()
    }

    pub fn requested(override_locale: Option<&str>) -> Self {
        match override_locale.map(str::trim) {
            None | Some("" | "system" | "auto" | "device") => Self::preferred(),
            Some(tag) => Self::from(tag),
        }
    }

    pub fn current() -> Self {
        LocaleCatalog::current()
    }

    pub fn available() -> impl Iterator<Item = Self> {
        LocaleCatalog::EMBEDDED_CATALOGS
            .iter()
            .map(|(tag, _)| Self::from(*tag))
    }

    pub fn make_current(&self) {
        LocaleCatalog::make_current(self);
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    pub fn direction(&self) -> CharacterDirection {
        LanguageIdentifier::from_str(&self.0)
            .map_or(CharacterDirection::LTR, |id| id.character_direction())
    }

    pub fn name(&self) -> &str {
        LocaleCatalog::name(&self.0)
    }

    pub fn translate(&self, id: &str) -> String {
        self.translate_with(id, &[])
    }

    pub fn translate_humanized(&self, id: &str) -> String {
        let translated = self.translate(id);
        if translated != id {
            translated
        } else {
            LocaleCatalog::humanize(id)
        }
    }

    pub fn translate_with(&self, id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
        LocaleCatalog::translate_with(self, id, args)
    }

    #[cfg(feature = "product")]
    pub fn slash_commands(&self, include_model: bool) -> Vec<vmux_api::chat::SlashCommandEntry> {
        let commands = vmux_api::chat::SlashCommand::DEFAULTS
            .iter()
            .copied()
            .chain(include_model.then_some(vmux_api::chat::SlashCommand::Model));
        commands
            .map(|command| vmux_api::chat::SlashCommandEntry {
                command,
                description: self.translate(command.description_key()),
                delegated: command.delegated(),
            })
            .collect()
    }

    pub fn load_overrides(&self, dir: &Path) {
        LocaleCatalog::load_overrides(self, dir);
    }

    pub fn register_catalog(&self, source: &str) -> Result<(), String> {
        LocaleCatalog::register_catalog(&self.0, source)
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
            return Self(DEFAULT_LOCALE.to_string());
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

pub(crate) struct LocaleCandidates<'a>(pub(crate) &'a str);

impl LocaleCandidates<'_> {
    pub(crate) fn list(&self) -> Vec<String> {
        let Ok(identifier) = LanguageIdentifier::from_str(self.0) else {
            return Vec::new();
        };
        let exact = identifier.to_string();
        let language = identifier.language.as_str();
        let fallback = match language {
            "zh" => {
                let is_traditional = identifier
                    .script
                    .is_some_and(|script| script.as_str().eq_ignore_ascii_case("Hant"))
                    || identifier
                        .region
                        .is_some_and(|region| matches!(region.as_str(), "TW" | "HK" | "MO"));
                Some(if is_traditional { "zh-Hant" } else { "zh-Hans" })
            }
            "pt" => Some("pt-BR"),
            _ => None,
        };
        let mut out = Vec::with_capacity(3);
        out.push(exact);
        if let Some(mapped) = fallback
            && !out.iter().any(|item| item == mapped)
        {
            out.push(mapped.to_string());
        }
        if !out.iter().any(|item| item == language) {
            out.push(language.to_string());
        }
        out
    }

    pub(crate) fn embedded_source(&self) -> Option<&'static str> {
        self.list()
            .into_iter()
            .find_map(|candidate| LocaleCatalog::embedded_source(&candidate))
    }

    pub(crate) fn build_bundle(
        &self,
        override_source: Option<&str>,
    ) -> Result<FluentBundle<FluentResource>, String> {
        let identifier = LanguageIdentifier::from_str(self.0).expect("normalized locale");
        let mut bundle = FluentBundle::new(vec![identifier]);
        let base_source = self.embedded_source().or_else(|| {
            override_source
                .is_none()
                .then(|| LocaleCatalog::embedded_source(DEFAULT_LOCALE))
                .flatten()
        });
        if let Some(base_source) = base_source
            && let Ok(base_resource) = FluentResource::try_new(base_source.to_string())
        {
            let _ = bundle.add_resource(base_resource);
        }
        if let Some(override_source) = override_source {
            let override_resource = FluentResource::try_new(override_source.to_string())
                .map_err(|(_, errors)| format!("{errors:?}"))?;
            bundle.add_resource_overriding(override_resource);
        }
        Ok(bundle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "product")]
    use std::collections::BTreeSet;

    fn seed_defaults() {
        if cfg!(not(feature = "product")) {
            Locale::from(DEFAULT_LOCALE)
                .register_catalog(
                    "locale-name = English (US)\ncommon-open = Open\ncommon-close = Close\ncommon-items = { $count } items\nsession-stage-in-progress = In progress\n",
                )
                .unwrap();
            Locale::from("ja")
                .register_catalog(
                    "locale-name = 日本語\ncommon-open = 開く\ncommon-items = { $count } 件\n",
                )
                .unwrap();
        }
    }

    #[cfg(feature = "product")]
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
        let english = LocaleCatalog::embedded_source(DEFAULT_LOCALE).unwrap();
        let disk_locales: BTreeSet<String> =
            std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales"))
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "ftl"))
                .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
                .collect();
        let embedded_locales: BTreeSet<String> = LocaleCatalog::EMBEDDED_CATALOGS
            .iter()
            .map(|(locale, _)| (*locale).to_string())
            .collect();
        assert_eq!(disk_locales, embedded_locales);
        for &(locale, source) in LocaleCatalog::EMBEDDED_CATALOGS {
            LocaleCatalog::bundle(locale);
            assert_eq!(
                message_ids(english),
                message_ids(source),
                "message IDs differ for {locale}"
            );
        }
    }

    #[cfg(feature = "product")]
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
        seed_defaults();
        assert_eq!(Locale::from("ja-JP").translate("common-open"), "開く");
        assert_eq!(Locale::from("en-GB").translate("common-open"), "Open");
    }

    #[test]
    fn missing_dynamic_labels_are_humanized() {
        seed_defaults();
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
        seed_defaults();
        assert_eq!(Locale::from("zz-ZZ").translate("common-open"), "Open");
        Locale::from("de")
            .register_catalog("common-open = Öffnen")
            .unwrap();
        assert_eq!(Locale::from("de").translate("common-close"), "Close");
    }

    #[test]
    fn formats_variables_and_plurals() {
        seed_defaults();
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
        seed_defaults();
        Locale::from("fr")
            .register_catalog("common-open = Ouvrir")
            .unwrap();
        assert_eq!(Locale::from("fr-FR").translate("common-open"), "Ouvrir");
        assert_eq!(Locale::from("fr-FR").translate("common-close"), "Close");
    }

    #[test]
    fn current_locale_translation_invalidates_cache_on_switch_and_registration() {
        seed_defaults();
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

    #[test]
    fn load_overrides_applies_language_then_region_and_preserves_valid_catalogs_on_error() {
        let dir = std::env::temp_dir().join(format!("vmux-i18n-overrides-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pt.ftl"), "common-open = Abrir PT\n").unwrap();
        std::fs::write(dir.join("pt-PT.ftl"), "common-open = Abrir PT-PT\n").unwrap();

        let locale = Locale::from("pt-PT");
        locale.load_overrides(&dir);
        assert_eq!(locale.translate("common-open"), "Abrir PT-PT");
        assert_eq!(Locale::from("pt").translate("common-open"), "Abrir PT");

        std::fs::write(dir.join("pt-PT.ftl"), "not valid = { $unterminated\n").unwrap();
        locale.load_overrides(&dir);
        assert_eq!(locale.translate("common-open"), "Abrir PT-PT");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "product")]
    #[test]
    fn slash_commands_localize_descriptions_and_toggle_model() {
        let english = Locale::from("en-US");
        let base = english.slash_commands(false);
        assert_eq!(base.len(), 3);
        assert_eq!(base[0].description, "Attach files");
        assert_eq!(base[1].description, "Resume a past session");
        assert_eq!(
            base[2].description,
            "Choose connectors for this conversation"
        );

        let japanese = Locale::from("ja");
        let with_model = japanese.slash_commands(true);
        assert_eq!(with_model.len(), 4);
        assert_eq!(with_model[0].description, "ファイルを添付");
        assert_eq!(with_model[3].description, "モデルを選択");
    }
}
