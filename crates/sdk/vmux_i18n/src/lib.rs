use std::fmt;
use std::path::Path;
use std::str::FromStr;
use unic_langid::{CharacterDirection, LanguageIdentifier};

use crate::cache::BundleCache;
use crate::candidates::{FluentCatalog, LocaleCandidates};
use crate::catalog::{CatalogState, EMBEDDED_CATALOGS};
use crate::overrides::OverrideDir;

mod cache;
mod candidates;
mod catalog;
mod overrides;
#[cfg(test)]
mod tests;

pub const DEFAULT_LOCALE: &str = "en-US";

pub fn translate(id: &str) -> String {
    BundleCache::with(|cache| cache.translate_current(id, &[]))
}

pub fn translate_with(id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
    BundleCache::with(|cache| cache.translate_current(id, args))
}

pub fn translate_humanized(id: &str) -> String {
    let translated = translate(id);
    if translated != id {
        return translated;
    }
    FluentCatalog(id).humanize()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Locale(String);

impl Locale {
    pub fn preferred() -> Self {
        CatalogState::preferred()
    }

    pub fn requested(override_locale: Option<&str>) -> Self {
        match override_locale.map(str::trim) {
            None | Some("" | "system" | "auto" | "device") => Self::preferred(),
            Some(tag) => Self::from(tag),
        }
    }

    pub fn current() -> Self {
        CatalogState::global().current()
    }

    pub fn available() -> impl Iterator<Item = Self> {
        EMBEDDED_CATALOGS.iter().map(|(tag, _)| Self::from(*tag))
    }

    pub fn make_current(&self) {
        CatalogState::global().make_current(self);
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn direction(&self) -> CharacterDirection {
        LanguageIdentifier::from_str(&self.0)
            .map_or(CharacterDirection::LTR, |id| id.character_direction())
    }

    pub fn name(&self) -> &str {
        LocaleCandidates(&self.0).autonym()
    }

    pub fn translate(&self, id: &str) -> String {
        self.translate_with(id, &[])
    }

    pub fn translate_humanized(&self, id: &str) -> String {
        let translated = self.translate(id);
        if translated != id {
            translated
        } else {
            FluentCatalog(id).humanize()
        }
    }

    pub fn translate_with(&self, id: &str, args: &[(&str, TranslationValue<'_>)]) -> String {
        BundleCache::with(|cache| cache.translate_for(self, id, args))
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
        OverrideDir(dir).load(self);
    }

    pub fn register_catalog(&self, source: &str) -> Result<(), String> {
        let bundle = FluentCatalog(&self.0).build_bundle(Some(source))?;
        let ext_gen = CatalogState::global().insert_external(&self.0, source);
        BundleCache::with(|cache| cache.insert_registered(&self.0, ext_gen, bundle));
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
