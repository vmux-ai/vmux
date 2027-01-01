use std::error::Error;
use std::fmt;
use std::iter::Map;
use std::path::Path;
use std::slice::Iter;
use std::str::FromStr;
pub use unic_langid::CharacterDirection;
use unic_langid::LanguageIdentifier;

use crate::cache::{CurrentTranslation, LocaleTranslation, RegisteredBundle};
use crate::candidates::{BuiltBundle, FluentCatalog, LocaleAutonym};
use crate::catalog::{
    CurrentLocaleApplied, EMBEDDED_CATALOGS, ExternalCatalogGen, GlobalCatalog, PreferredLocale,
};
use crate::overrides::OverrideDir;

mod cache;
mod candidates;
mod catalog;
mod overrides;
#[cfg(test)]
mod tests;

pub const DEFAULT_LOCALE: &str = "en-US";

pub fn translate(id: &str) -> String {
    CurrentTranslation::from((GlobalCatalog::default().0, id, [].as_slice())).0
}

pub fn translate_with(id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
    CurrentTranslation::from((GlobalCatalog::default().0, id, args)).0
}

pub fn translate_humanized(id: &str) -> String {
    let translated = translate(id);
    if translated != id {
        return translated;
    }
    String::from(FluentCatalog(id))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogError {
    InvalidFluentSource(String),
    ResourceConflict(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFluentSource(detail) => {
                write!(f, "invalid Fluent catalog source: {detail}")
            }
            Self::ResourceConflict(detail) => {
                write!(f, "Fluent catalog resource conflict: {detail}")
            }
        }
    }
}

impl Error for CatalogError {}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Locale(String);

impl Default for Locale {
    fn default() -> Self {
        PreferredLocale::default().0
    }
}

impl AsRef<str> for Locale {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl<S: AsRef<str>> From<Option<S>> for Locale {
    fn from(override_locale: Option<S>) -> Self {
        match override_locale.as_ref().map(|value| value.as_ref().trim()) {
            None | Some("" | "system" | "auto" | "device") => Self::default(),
            Some(tag) => Self::from(tag),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CurrentLocale;

impl From<CurrentLocale> for Locale {
    fn from(_: CurrentLocale) -> Self {
        Self::from(GlobalCatalog::default().0)
    }
}

impl From<&Locale> for CurrentLocale {
    fn from(locale: &Locale) -> Self {
        let _ = CurrentLocaleApplied::from((GlobalCatalog::default().0, locale));
        Self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AvailableLocales;

impl IntoIterator for AvailableLocales {
    type Item = Locale;
    type IntoIter = Map<
        Iter<'static, (&'static str, &'static str)>,
        fn(&(&'static str, &'static str)) -> Locale,
    >;

    fn into_iter(self) -> Self::IntoIter {
        EMBEDDED_CATALOGS.iter().map(|&(tag, _)| Locale::from(tag))
    }
}

impl From<&Locale> for CharacterDirection {
    fn from(locale: &Locale) -> Self {
        LanguageIdentifier::from_str(&locale.0)
            .map_or(CharacterDirection::LTR, |id| id.character_direction())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Autonym<'a>(pub &'a str);

impl<'a> From<&'a Locale> for Autonym<'a> {
    fn from(locale: &'a Locale) -> Self {
        Self(LocaleAutonym::from(locale.0.as_str()).0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LocalizedText<'a>(pub &'a Locale, pub &'a str);

impl From<LocalizedText<'_>> for String {
    fn from(LocalizedText(locale, id): LocalizedText<'_>) -> Self {
        String::from(LocaleTranslation(
            GlobalCatalog::default().0,
            locale,
            id,
            [].as_slice(),
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HumanizedText<'a>(pub &'a Locale, pub &'a str);

impl From<HumanizedText<'_>> for String {
    fn from(HumanizedText(locale, id): HumanizedText<'_>) -> Self {
        let translated = String::from(LocalizedText(locale, id));
        if translated != id {
            translated
        } else {
            String::from(FluentCatalog(id))
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FormattedText<'a>(
    pub &'a Locale,
    pub &'a str,
    pub &'a [(&'a str, TranslationValue<'a>)],
);

impl From<FormattedText<'_>> for String {
    fn from(FormattedText(locale, id, args): FormattedText<'_>) -> Self {
        String::from(LocaleTranslation(
            GlobalCatalog::default().0,
            locale,
            id,
            args,
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OverridesLoaded;

impl<P: AsRef<Path>> From<(&Locale, P)> for OverridesLoaded {
    fn from((locale, dir): (&Locale, P)) -> Self {
        let _ = OverrideDir::from((dir.as_ref(), locale));
        Self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CatalogRegistered;

impl TryFrom<(&Locale, &str)> for CatalogRegistered {
    type Error = CatalogError;

    fn try_from((locale, source): (&Locale, &str)) -> Result<Self, Self::Error> {
        let bundle = BuiltBundle::try_from((locale.0.as_str(), Some(source)))?.0;
        let state = GlobalCatalog::default().0;
        let ext_gen = ExternalCatalogGen::from((state, locale.0.as_str(), source)).0;
        let _ = RegisteredBundle::from((state, locale.0.as_str(), ext_gen, bundle));
        Ok(Self)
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

impl From<Locale> for String {
    fn from(locale: Locale) -> Self {
        locale.0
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
