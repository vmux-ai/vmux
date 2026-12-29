use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource};

use crate::candidates::{BuiltBundle, ExactEmbeddedCatalog};
use crate::catalog::{CatalogState, ResolvedTag};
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

struct FormattedMessage(Option<String>);

impl From<(&ConcurrentBundle, &str, Option<&FluentArgs<'_>>)> for FormattedMessage {
    fn from((bundle, id, args): (&ConcurrentBundle, &str, Option<&FluentArgs<'_>>)) -> Self {
        let Some(pattern) = bundle.get_message(id).and_then(|message| message.value()) else {
            return Self(None);
        };
        let mut errors = Vec::new();
        let value = bundle.format_pattern(pattern, args, &mut errors);
        Self(errors.is_empty().then(|| value.into_owned()))
    }
}

struct LoadedTagBundle(Arc<ConcurrentBundle>);

impl From<(&CatalogState, &str, u64)> for LoadedTagBundle {
    fn from((state, tag, ext_gen): (&CatalogState, &str, u64)) -> Self {
        let external = (ext_gen != 0)
            .then(|| {
                state
                    .external
                    .read()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get(tag)
                    .cloned()
            })
            .flatten();
        let entry_rev = external.as_ref().map_or(0, |(rev, _)| *rev);
        {
            let mut cache = state
                .cache
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = cache.table.bundles.get_mut(tag)
                && entry.entry_rev == entry_rev
            {
                entry.seen_gen = ext_gen;
                return Self(Arc::clone(&entry.bundle));
            }
        }
        let bundle = Arc::new(
            BuiltBundle::try_from((tag, external.as_ref().map(|(_, source)| source.as_str())))
                .unwrap_or_else(|error| panic!("invalid {tag} Fluent catalog: {error}"))
                .0,
        );
        state
            .cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .table
            .bundles
            .insert(
                tag.to_string(),
                CachedBundle {
                    seen_gen: ext_gen,
                    entry_rev,
                    bundle: Arc::clone(&bundle),
                },
            );
        Self(bundle)
    }
}

struct TagMessage(Option<String>);

impl From<(&CatalogState, &str, &str, Option<&FluentArgs<'_>>, u64)> for TagMessage {
    fn from(
        (state, tag, id, args, ext_gen): (&CatalogState, &str, &str, Option<&FluentArgs<'_>>, u64),
    ) -> Self {
        let fast = state
            .cache
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .table
            .bundles
            .get(tag)
            .filter(|entry| entry.seen_gen == ext_gen)
            .map(|entry| Arc::clone(&entry.bundle));
        let bundle = fast.unwrap_or_else(|| LoadedTagBundle::from((state, tag, ext_gen)).0);
        Self(FormattedMessage::from((bundle.as_ref(), id, args)).0)
    }
}

struct EmbeddedDefaultMessage(Option<String>);

impl From<(&CatalogState, &str, Option<&FluentArgs<'_>>)> for EmbeddedDefaultMessage {
    fn from((state, id, args): (&CatalogState, &str, Option<&FluentArgs<'_>>)) -> Self {
        let cached = state
            .cache
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .table
            .embedded_default
            .clone();
        if let Some(bundle) = cached {
            return Self(FormattedMessage::from((bundle.as_ref(), id, args)).0);
        }
        let Some(source) = ExactEmbeddedCatalog::from(DEFAULT_LOCALE).0 else {
            return Self(None);
        };
        let built = Arc::new(
            BuiltBundle::try_from((DEFAULT_LOCALE, source))
                .unwrap_or_else(|error| panic!("invalid {DEFAULT_LOCALE} Fluent catalog: {error}"))
                .0,
        );
        let bundle = {
            let mut cache = state
                .cache
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            Arc::clone(cache.table.embedded_default.get_or_insert(built))
        };
        Self(FormattedMessage::from((bundle.as_ref(), id, args)).0)
    }
}

struct FallbackTranslation(String);

impl<'a>
    From<(
        &CatalogState,
        &str,
        &str,
        &[(&'a str, TranslationValue<'a>)],
        u64,
    )> for FallbackTranslation
{
    fn from(
        (state, tag, id, args, ext_gen): (
            &CatalogState,
            &str,
            &str,
            &[(&'a str, TranslationValue<'a>)],
            u64,
        ),
    ) -> Self {
        let fluent_args = FluentArgMap::from(args);
        let arg_ref = fluent_args.0.as_ref();
        let translated = TagMessage::from((state, tag, id, arg_ref, ext_gen))
            .0
            .or_else(|| {
                (tag != DEFAULT_LOCALE)
                    .then(|| TagMessage::from((state, DEFAULT_LOCALE, id, arg_ref, ext_gen)).0)
                    .flatten()
            })
            .or_else(|| {
                (ext_gen != 0)
                    .then(|| EmbeddedDefaultMessage::from((state, id, arg_ref)).0)
                    .flatten()
            })
            .unwrap_or_else(|| id.to_string());
        Self(translated)
    }
}

#[derive(Default)]
pub(crate) struct BundleCache {
    current: Option<(u64, u64, String)>,
    table: BundleTable,
}

pub(crate) struct RegisteredBundle(pub(crate) ());

impl From<(&CatalogState, &str, u64, ConcurrentBundle)> for RegisteredBundle {
    fn from((state, tag, ext_gen, bundle): (&CatalogState, &str, u64, ConcurrentBundle)) -> Self {
        state
            .cache
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .table
            .bundles
            .insert(
                tag.to_string(),
                CachedBundle {
                    seen_gen: ext_gen,
                    entry_rev: ext_gen,
                    bundle: Arc::new(bundle),
                },
            );
        Self(())
    }
}

pub(crate) struct CurrentTranslation(pub(crate) String);

impl<'a> From<(&CatalogState, &str, &[(&'a str, TranslationValue<'a>)])> for CurrentTranslation {
    fn from((state, id, args): (&CatalogState, &str, &[(&'a str, TranslationValue<'a>)])) -> Self {
        let cur_gen = state.current_gen.load(Ordering::Acquire);
        let ext_gen = state.external_gen.load(Ordering::Acquire);
        let cached_tag = state
            .cache
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .current
            .as_ref()
            .filter(|(c, e, _)| *c == cur_gen && *e == ext_gen)
            .map(|(_, _, tag)| tag.clone());
        let tag = match cached_tag {
            Some(tag) => tag,
            None => {
                let current = Locale::from(state);
                let resolved = ResolvedTag::from((state, current.as_str(), ext_gen))
                    .0
                    .into_owned();
                state
                    .cache
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .current = Some((cur_gen, ext_gen, resolved.clone()));
                resolved
            }
        };
        Self(FallbackTranslation::from((state, tag.as_str(), id, args, ext_gen)).0)
    }
}

pub(crate) struct LocaleTranslation(pub(crate) String);

impl<'a>
    From<(
        &CatalogState,
        &Locale,
        &str,
        &[(&'a str, TranslationValue<'a>)],
    )> for LocaleTranslation
{
    fn from(
        (state, locale, id, args): (
            &CatalogState,
            &Locale,
            &str,
            &[(&'a str, TranslationValue<'a>)],
        ),
    ) -> Self {
        let ext_gen = state.external_gen.load(Ordering::Acquire);
        let tag = ResolvedTag::from((state, locale.as_str(), ext_gen)).0;
        Self(FallbackTranslation::from((state, tag.as_ref(), id, args, ext_gen)).0)
    }
}
