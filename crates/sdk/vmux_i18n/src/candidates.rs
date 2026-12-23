use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;
use std::str::FromStr;
use unic_langid::LanguageIdentifier;

use crate::catalog::EMBEDDED_CATALOGS;
use crate::{CatalogError, DEFAULT_LOCALE};

pub(crate) struct LocaleCandidates<'a>(pub(crate) &'a str);

impl<'a> LocaleCandidates<'a> {
    pub(crate) fn exact_embedded(&self) -> Option<&'static str> {
        EMBEDDED_CATALOGS
            .iter()
            .find_map(|&(candidate, source)| (candidate == self.0).then_some(source))
    }

    pub(crate) fn autonym(&self) -> &'a str {
        self.exact_embedded()
            .and_then(|source| {
                source
                    .lines()
                    .find_map(|line| line.strip_prefix("locale-name = "))
            })
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(self.0)
    }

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
            .find_map(|candidate| LocaleCandidates(&candidate).exact_embedded())
    }
}

pub(crate) struct FluentCatalog<'a>(pub(crate) &'a str);

impl FluentCatalog<'_> {
    pub(crate) fn humanize(&self) -> String {
        let mut value = self
            .0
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

    pub(crate) fn build_bundle(
        &self,
        override_source: Option<&str>,
    ) -> Result<FluentBundle<FluentResource>, CatalogError> {
        let identifier = LanguageIdentifier::from_str(self.0).expect("normalized locale");
        let mut bundle = FluentBundle::new_concurrent(vec![identifier]);
        let base_source = LocaleCandidates(self.0).embedded_source().or_else(|| {
            override_source
                .is_none()
                .then(|| LocaleCandidates(DEFAULT_LOCALE).exact_embedded())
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
        Ok(bundle)
    }

    pub(crate) fn bundle_from_source(
        &self,
        source: &str,
    ) -> Result<FluentBundle<FluentResource>, CatalogError> {
        let identifier = LanguageIdentifier::from_str(self.0).expect("normalized locale");
        let resource = FluentResource::try_new(source.to_string())
            .map_err(|(_, errors)| CatalogError::InvalidFluentSource(format!("{errors:?}")))?;
        let mut bundle = FluentBundle::new_concurrent(vec![identifier]);
        bundle
            .add_resource(resource)
            .map_err(|e| CatalogError::ResourceConflict(format!("{e:?}")))?;
        Ok(bundle)
    }
}
