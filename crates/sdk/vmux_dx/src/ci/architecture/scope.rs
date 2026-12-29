use std::error::Error;

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::Result as DxResult;

use super::spec::{LayerKind, LayerSpec};

pub struct LayerMatcher {
    sdk: GlobSet,
    features: GlobSet,
    apps: GlobSet,
    drivers: GlobSet,
    has_any_pattern: bool,
}

impl TryFrom<&LayerSpec> for LayerMatcher {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(spec: &LayerSpec) -> DxResult<Self> {
        let has_any_pattern = !spec.sdk.is_empty()
            || !spec.features.is_empty()
            || !spec.apps.is_empty()
            || !spec.drivers.is_empty();
        Ok(Self {
            sdk: CompiledGlobs::try_from(spec.sdk.as_slice())?.0,
            features: CompiledGlobs::try_from(spec.features.as_slice())?.0,
            apps: CompiledGlobs::try_from(spec.apps.as_slice())?.0,
            drivers: CompiledGlobs::try_from(spec.drivers.as_slice())?.0,
            has_any_pattern,
        })
    }
}

pub(super) struct CompiledGlobs(pub(super) GlobSet);

impl TryFrom<&[String]> for CompiledGlobs {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(patterns: &[String]) -> DxResult<Self> {
        let mut builder = GlobSetBuilder::new();
        for raw in patterns {
            let trimmed = raw.trim().trim_end_matches('/');
            if trimmed.is_empty() {
                return Err("Glob pattern must not be empty".into());
            }
            builder.add(Glob::new(trimmed)?);
            if !trimmed.ends_with("/**") {
                builder.add(Glob::new(&format!("{trimmed}/**"))?);
            }
        }
        Ok(Self(builder.build()?))
    }
}

#[derive(Clone, Copy)]
pub(super) enum LayerMatch<'a> {
    Single(&'a LayerMatcher, &'a str, LayerKind),
    Any(&'a LayerMatcher, &'a str, &'a [LayerKind]),
}

impl From<LayerMatch<'_>> for bool {
    fn from(query: LayerMatch<'_>) -> Self {
        match query {
            LayerMatch::Single(matcher, rel_path, layer) => {
                let normalized = rel_path.replace('\\', "/");
                match layer {
                    LayerKind::Sdk => matcher.sdk.is_match(&normalized),
                    LayerKind::Features => matcher.features.is_match(&normalized),
                    LayerKind::Apps => matcher.apps.is_match(&normalized),
                    LayerKind::Drivers => matcher.drivers.is_match(&normalized),
                }
            }
            LayerMatch::Any(matcher, rel_path, layers) => {
                if layers.is_empty() {
                    if !matcher.has_any_pattern {
                        return true;
                    }
                    return [
                        LayerKind::Sdk,
                        LayerKind::Features,
                        LayerKind::Apps,
                        LayerKind::Drivers,
                    ]
                    .into_iter()
                    .any(|layer| bool::from(LayerMatch::Single(matcher, rel_path, layer)));
                }
                layers
                    .iter()
                    .any(|layer| bool::from(LayerMatch::Single(matcher, rel_path, *layer)))
            }
        }
    }
}

pub(super) struct PathScope {
    matcher: LayerMatcher,
    include: GlobSet,
    exclude: GlobSet,
    layers: Vec<LayerKind>,
    has_include: bool,
    has_exclude: bool,
}

impl TryFrom<(&LayerSpec, &[String], &[LayerKind], &[String])> for PathScope {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (layer_spec, crate_globs, layers, exclude_globs): (
            &LayerSpec,
            &[String],
            &[LayerKind],
            &[String],
        ),
    ) -> DxResult<Self> {
        Ok(Self {
            matcher: LayerMatcher::try_from(layer_spec)?,
            include: CompiledGlobs::try_from(crate_globs)?.0,
            exclude: CompiledGlobs::try_from(exclude_globs)?.0,
            layers: layers.to_vec(),
            has_include: !crate_globs.is_empty(),
            has_exclude: !exclude_globs.is_empty(),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct PathScopeMatch<'a>(pub(super) &'a PathScope, pub(super) &'a str);

impl From<PathScopeMatch<'_>> for bool {
    fn from(PathScopeMatch(scope, rel_path): PathScopeMatch<'_>) -> Self {
        let normalized = rel_path.replace('\\', "/");
        if scope.has_exclude && scope.exclude.is_match(&normalized) {
            return false;
        }
        if !scope.has_include && scope.layers.is_empty() {
            return bool::from(LayerMatch::Any(&scope.matcher, &normalized, &[]));
        }
        let glob_hit = scope.has_include && scope.include.is_match(&normalized);
        let layer_hit = !scope.layers.is_empty()
            && bool::from(LayerMatch::Any(&scope.matcher, &normalized, &scope.layers));
        glob_hit || layer_hit
    }
}
