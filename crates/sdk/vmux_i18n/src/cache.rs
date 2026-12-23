use std::collections::HashMap;
use std::sync::Arc;

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource};

use crate::candidates::{FluentCatalog, LocaleCandidates};
use crate::catalog::CatalogState;
use crate::{DEFAULT_LOCALE, Locale, TranslationValue};

type ConcurrentBundle = FluentBundle<FluentResource>;

struct CachedBundle {
    seen_gen: u64,
    entry_rev: u64,
    bundle: Arc<ConcurrentBundle>,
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
    embedded_default: Option<Arc<ConcurrentBundle>>,
}

impl BundleTable {
    fn format_message(
        bundle: &ConcurrentBundle,
        id: &str,
        args: Option<&FluentArgs<'_>>,
    ) -> Option<String> {
        let pattern = bundle.get_message(id)?.value()?;
        let mut errors = Vec::new();
        let value = bundle.format_pattern(pattern, args, &mut errors);
        errors.is_empty().then(|| value.into_owned())
    }

    fn format_tag(
        state: &CatalogState,
        tag: &str,
        id: &str,
        args: Option<&FluentArgs<'_>>,
        ext_gen: u64,
    ) -> Option<String> {
        let fast = state.with_cache_read(|cache| {
            cache
                .table
                .bundles
                .get(tag)
                .filter(|entry| entry.seen_gen == ext_gen)
                .map(|entry| Arc::clone(&entry.bundle))
        });
        let bundle = match fast {
            Some(bundle) => bundle,
            None => Self::load_tag(state, tag, ext_gen),
        };
        Self::format_message(&bundle, id, args)
    }

    fn load_tag(state: &CatalogState, tag: &str, ext_gen: u64) -> Arc<ConcurrentBundle> {
        let external = (ext_gen != 0).then(|| state.external_entry(tag)).flatten();
        let entry_rev = external.as_ref().map_or(0, |(rev, _)| *rev);
        if let Some(reused) = state.with_cache_write(|cache| {
            let entry = cache.table.bundles.get_mut(tag)?;
            if entry.entry_rev == entry_rev {
                entry.seen_gen = ext_gen;
                return Some(Arc::clone(&entry.bundle));
            }
            None
        }) {
            return reused;
        }
        let bundle = Arc::new(
            FluentCatalog(tag)
                .build_bundle(external.as_ref().map(|(_, source)| source.as_str()))
                .unwrap_or_else(|error| panic!("invalid {tag} Fluent catalog: {error}")),
        );
        state.with_cache_write(|cache| {
            cache.table.bundles.insert(
                tag.to_string(),
                CachedBundle {
                    seen_gen: ext_gen,
                    entry_rev,
                    bundle: Arc::clone(&bundle),
                },
            );
        });
        bundle
    }

    fn format_embedded_default(
        state: &CatalogState,
        id: &str,
        args: Option<&FluentArgs<'_>>,
    ) -> Option<String> {
        if let Some(bundle) = state.with_cache_read(|cache| cache.table.embedded_default.clone()) {
            return Self::format_message(&bundle, id, args);
        }
        let source = LocaleCandidates(DEFAULT_LOCALE).exact_embedded()?;
        let built = Arc::new(
            FluentCatalog(DEFAULT_LOCALE)
                .bundle_from_source(source)
                .unwrap_or_else(|error| panic!("invalid {DEFAULT_LOCALE} Fluent catalog: {error}")),
        );
        let bundle = state.with_cache_write(|cache| {
            Arc::clone(cache.table.embedded_default.get_or_insert(built))
        });
        Self::format_message(&bundle, id, args)
    }
}

#[derive(Default)]
pub(crate) struct BundleCache {
    current: Option<(u64, u64, String)>,
    table: BundleTable,
}

impl BundleCache {
    pub(crate) fn insert_registered(&mut self, tag: &str, ext_gen: u64, bundle: ConcurrentBundle) {
        self.table.bundles.insert(
            tag.to_string(),
            CachedBundle {
                seen_gen: ext_gen,
                entry_rev: ext_gen,
                bundle: Arc::new(bundle),
            },
        );
    }

    pub(crate) fn translate_current(
        state: &CatalogState,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
    ) -> String {
        let (cur_gen, ext_gen) = state.generations();
        let cached_tag = state.with_cache_read(|cache| {
            cache
                .current
                .as_ref()
                .filter(|(c, e, _)| *c == cur_gen && *e == ext_gen)
                .map(|(_, _, tag)| tag.clone())
        });
        let tag = match cached_tag {
            Some(tag) => tag,
            None => {
                let resolved = state
                    .resolve_tag(state.current().as_str(), ext_gen)
                    .into_owned();
                state.with_cache_write(|cache| {
                    cache.current = Some((cur_gen, ext_gen, resolved.clone()));
                });
                resolved
            }
        };
        Self::format_fallback(state, &tag, id, args, ext_gen)
    }

    pub(crate) fn translate_for(
        state: &CatalogState,
        locale: &Locale,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
    ) -> String {
        let ext_gen = state.external_gen();
        let tag = state.resolve_tag(locale.as_str(), ext_gen);
        Self::format_fallback(state, tag.as_ref(), id, args, ext_gen)
    }

    fn format_fallback(
        state: &CatalogState,
        tag: &str,
        id: &str,
        args: &[(&str, TranslationValue<'_>)],
        ext_gen: u64,
    ) -> String {
        let fluent_args = FluentArgMap::from(args);
        let arg_ref = fluent_args.0.as_ref();
        BundleTable::format_tag(state, tag, id, arg_ref, ext_gen)
            .or_else(|| {
                (tag != DEFAULT_LOCALE)
                    .then(|| BundleTable::format_tag(state, DEFAULT_LOCALE, id, arg_ref, ext_gen))
                    .flatten()
            })
            .or_else(|| {
                (ext_gen != 0)
                    .then(|| BundleTable::format_embedded_default(state, id, arg_ref))
                    .flatten()
            })
            .unwrap_or_else(|| id.to_string())
    }
}
