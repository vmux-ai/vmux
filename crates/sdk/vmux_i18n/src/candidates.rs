use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;
use std::str::FromStr;
use unic_langid::LanguageIdentifier;

use crate::catalog::EMBEDDED_CATALOGS;
use crate::{CatalogError, DEFAULT_LOCALE};

pub(crate) struct ExactEmbeddedCatalog(pub(crate) Option<&'static str>);

impl From<&str> for ExactEmbeddedCatalog {
    fn from(tag: &str) -> Self {
        Self(
            EMBEDDED_CATALOGS
                .iter()
                .find_map(|&(candidate, source)| (candidate == tag).then_some(source)),
        )
    }
}

pub(crate) struct LocaleAutonym<'a>(pub(crate) &'a str);

impl<'a> From<&'a str> for LocaleAutonym<'a> {
    fn from(tag: &'a str) -> Self {
        let name = ExactEmbeddedCatalog::from(tag)
            .0
            .and_then(|source| {
                source
                    .lines()
                    .find_map(|line| line.strip_prefix("locale-name = "))
            })
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(tag);
        Self(name)
    }
}

pub(crate) struct LocaleCandidates<'a>(pub(crate) &'a str);

impl From<LocaleCandidates<'_>> for Vec<String> {
    fn from(candidates: LocaleCandidates<'_>) -> Self {
        let Ok(identifier) = LanguageIdentifier::from_str(candidates.0) else {
            return Self::new();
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
        let mut out = Self::with_capacity(3);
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
}

pub(crate) struct FluentCatalog<'a>(pub(crate) &'a str);

impl From<FluentCatalog<'_>> for String {
    fn from(catalog: FluentCatalog<'_>) -> Self {
        let mut value = catalog
            .0
            .split(['_', '-'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(first) = value.chars().next() {
            value.replace_range(..first.len_utf8(), &first.to_uppercase().collect::<Self>());
        }
        value
    }
}

pub(crate) struct BuiltBundle(pub(crate) FluentBundle<FluentResource>);

impl TryFrom<(&str, Option<&str>)> for BuiltBundle {
    type Error = CatalogError;

    fn try_from((tag, override_source): (&str, Option<&str>)) -> Result<Self, Self::Error> {
        let identifier = LanguageIdentifier::from_str(tag).expect("normalized locale");
        let mut bundle = FluentBundle::new_concurrent(vec![identifier]);
        let embedded = Vec::<String>::from(LocaleCandidates(tag))
            .into_iter()
            .find_map(|candidate| ExactEmbeddedCatalog::from(candidate.as_str()).0);
        let base_source = embedded.or_else(|| {
            override_source
                .is_none()
                .then(|| ExactEmbeddedCatalog::from(DEFAULT_LOCALE).0)
                .flatten()
        });
        if let Some(base_source) = base_source
            && let Ok(base_resource) = FluentResource::try_new(base_source.to_string())
        {
            let _ = bundle.add_resource(base_resource);
        }
        if let Some(override_source) = override_source {
            let override_resource = FluentResource::try_new(override_source.to_string())
                .map_err(|(_, errors)| CatalogError::InvalidFluentSource(format!("{errors:?}")))?;
            bundle.add_resource_overriding(override_resource);
        }
        Ok(Self(bundle))
    }
}

impl TryFrom<(&str, &str)> for BuiltBundle {
    type Error = CatalogError;

    fn try_from((tag, source): (&str, &str)) -> Result<Self, Self::Error> {
        let identifier = LanguageIdentifier::from_str(tag).expect("normalized locale");
        let resource = FluentResource::try_new(source.to_string())
            .map_err(|(_, errors)| CatalogError::InvalidFluentSource(format!("{errors:?}")))?;
        let mut bundle = FluentBundle::new_concurrent(vec![identifier]);
        bundle
            .add_resource(resource)
            .map_err(|e| CatalogError::ResourceConflict(format!("{e:?}")))?;
        Ok(Self(bundle))
    }
}
