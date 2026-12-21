use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use std::cell::RefCell;
use std::collections::HashMap;

use crate::candidates::{FluentCatalog, LocaleCandidates};
use crate::catalog::CatalogState;
use crate::{DEFAULT_LOCALE, Locale, TranslationValue};

struct CachedBundle {
    seen_gen: u64,
    entry_rev: u64,
    bundle: FluentBundle<FluentResource>,
}

impl CachedBundle {
    fn format_message(&self, id: &str, args: Option<&FluentArgs<'_>>) -> Option<String> {
        let pattern = self.bundle.get_message(id)?.value()?;
        let mut errors = Vec::new();
        let value = self.bundle.format_pattern(pattern, args, &mut errors);
        errors.is_empty().then(|| value.into_owned())
    }
}

struct FluentArgMap<'a>(Option<FluentArgs<'a>>);

impl<'a> From<&[(&'a str, TranslationValue<'a>)]> for FluentArgMap<'a> {
    fn from(args: &[(&'a str, TranslationValue<'a>)]) -> Self {
        if args.is_empty() {
            return Self(None);
        }
        let mut map = FluentArgs::with_capacity(args.len());
        for (name, value) in args {
            match value {
                TranslationValue::String(v) => map.set(*name, *v),
                TranslationValue::Number(v) => map.set(*name, *v),
            }
        }
        Self(Some(map))
    }
}

#[derive(Default)]
struct BundleTable {
    bundles: HashMap<String, CachedBundle>,
    embedded_default: Option<CachedBundle>,
}

impl BundleTable {
    fn insert_registered(&mut self, tag: &str, ext_gen: u64, bundle: FluentBundle<FluentResource>) {
        self.bundles.insert(
            tag.to_string(),
            CachedBundle {
                seen_gen: ext_gen,
                entry_rev: ext_gen,
                bundle,
            },
        );
    }

    fn format_tag(
        &mut self,
        tag: &str,
        id: &str,
        args: Option<&FluentArgs<'_>>,
        ext_gen: u64,
    ) -> Option<String> {
        let needs_check = self
            .bundles
            .get(tag)
            .is_none_or(|entry| entry.seen_gen != ext_gen);
        if needs_check {
            let external = (ext_gen != 0)
                .then(|| CatalogState::global().external_entry(tag))
                .flatten();
            let entry_rev = external.as_ref().map_or(0, |(rev, _)| *rev);
            let reused = self
                .bundles
                .get_mut(tag)
                .filter(|entry| entry.entry_rev == entry_rev)
                .map(|entry| entry.seen_gen = ext_gen)
                .is_some();
            if !reused {
                let bundle = FluentCatalog(tag)
                    .build_bundle(external.as_ref().map(|(_, source)| source.as_str()))
                    .unwrap_or_else(|error| panic!("invalid {tag} Fluent catalog: {error}"));
                self.bundles.insert(
                    tag.to_string(),
                    CachedBundle {
                        seen_gen: ext_gen,
                        entry_rev,
                        bundle,
                    },
                );
            }
        }
        self.bundles.get(tag)?.format_message(id, args)
    }

    fn format_embedded_default(
        &mut self,
        id: &str,
        args: Option<&FluentArgs<'_>>,
    ) -> Option<String> {
        let source = LocaleCandidates(DEFAULT_LOCALE).exact_embedded()?;
        let entry = self.embedded_default.get_or_insert_with(|| CachedBundle {
            seen_gen: 0,
            entry_rev: 0,
            bundle: FluentCatalog(DEFAULT_LOCALE)
                .bundle_from_source(source)
                .unwrap_or_else(|error| panic!("invalid {DEFAULT_LOCALE} Fluent catalog: {error}")),
        });
        entry.format_message(id, args)
    }
}

#[derive(Default)]
pub(crate) struct BundleCache {
    current: Option<(u64, u64, String)>,
    table: BundleTable,
}

impl BundleCache {
    pub(crate) fn with<R>(f: impl FnOnce(&mut Self) -> R) -> R {
        thread_local! {
            static CACHE: RefCell<BundleCache> = RefCell::new(BundleCache::default());
        }
        CACHE.with_borrow_mut(f)
    }

    pub(crate) fn translate_current(
        &mut self,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
    ) -> String {
        let state = CatalogState::global();
        let (cur_gen, ext_gen) = state.generations();
        let stale = self
            .current
            .as_ref()
            .is_none_or(|(c, e, _)| *c != cur_gen || *e != ext_gen);
        if stale {
            let resolved = state
                .resolve_tag(state.current().as_str(), ext_gen)
                .into_owned();
            self.current = Some((cur_gen, ext_gen, resolved));
        }
        let tag = self.current.as_ref().unwrap().2.clone();
        self.format_fallback(&tag, id, args, ext_gen)
    }

    pub(crate) fn translate_for(
        &mut self,
        locale: &Locale,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
    ) -> String {
        let state = CatalogState::global();
        let ext_gen = state.external_gen();
        let tag = state.resolve_tag(locale.as_str(), ext_gen);
        self.format_fallback(tag.as_ref(), id, args, ext_gen)
    }

    pub(crate) fn insert_registered(
        &mut self,
        tag: &str,
        ext_gen: u64,
        bundle: FluentBundle<FluentResource>,
    ) {
        self.table.insert_registered(tag, ext_gen, bundle);
    }

    fn format_fallback(
        &mut self,
        tag: &str,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
        ext_gen: u64,
    ) -> String {
        let fluent_args = FluentArgMap::from(args);
        let arg_ref = fluent_args.0.as_ref();
        self.table
            .format_tag(tag, id, arg_ref, ext_gen)
            .or_else(|| {
                (tag != DEFAULT_LOCALE)
                    .then(|| self.table.format_tag(DEFAULT_LOCALE, id, arg_ref, ext_gen))
                    .flatten()
            })
            .or_else(|| {
                (ext_gen != 0)
                    .then(|| self.table.format_embedded_default(id, arg_ref))
                    .flatten()
            })
            .unwrap_or_else(|| id.to_string())
    }
}
