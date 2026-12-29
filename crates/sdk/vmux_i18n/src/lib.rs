use std::error::Error;
use std::fmt;
use std::path::Path;
use std::str::FromStr;
use unic_langid::{CharacterDirection, LanguageIdentifier};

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

impl Locale {
    pub fn preferred() -> Self {
        PreferredLocale::default().0
    }

    pub fn requested(override_locale: Option<&str>) -> Self {
        match override_locale.map(str::trim) {
            None | Some("" | "system" | "auto" | "device") => Self::preferred(),
            Some(tag) => Self::from(tag),
        }
    }

    pub fn current() -> Self {
        Self::from(GlobalCatalog::default().0)
    }

    pub fn available() -> impl Iterator<Item = Self> {
        EMBEDDED_CATALOGS.iter().map(|(tag, _)| Self::from(*tag))
    }

    pub fn make_current(&self) {
        let _ = CurrentLocaleApplied::from((GlobalCatalog::default().0, self));
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn direction(&self) -> CharacterDirection {
        LanguageIdentifier::from_str(&self.0)
            .map_or(CharacterDirection::LTR, |id| id.character_direction())
    }

    pub fn name(&self) -> &str {
        LocaleAutonym::from(self.0.as_str()).0
    }

    pub fn translate(&self, id: &str) -> String {
        self.translate_with(id, &[])
    }

    pub fn translate_humanized(&self, id: &str) -> String {
        let translated = self.translate(id);
        if translated != id {
            translated
        } else {
            String::from(FluentCatalog(id))
        }
    }

    pub fn translate_with(&self, id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
        LocaleTranslation::from((GlobalCatalog::default().0, self, id, args)).0
    }

    pub fn load_overrides(&self, dir: &Path) {
        let _ = OverrideDir::from((dir, self));
    }

    pub fn register_catalog(&self, source: &str) -> Result<(), CatalogError> {
        let bundle = BuiltBundle::try_from((self.0.as_str(), Some(source)))?.0;
        let state = GlobalCatalog::default().0;
        let ext_gen = ExternalCatalogGen::from((state, self.0.as_str(), source)).0;
        let _ = RegisteredBundle::from((state, self.0.as_str(), ext_gen, bundle));
        Ok(())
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
