use std::error::Error;

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::Result as DxResult;

use super::spec::{LayerKind, LayerSpec};

pub struct LayerMatcher {
    sdk: CompiledGlobs,
    features: CompiledGlobs,
    apps: CompiledGlobs,
    drivers: CompiledGlobs,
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
            sdk: CompiledGlobs::try_from(spec.sdk.as_slice())?,
            features: CompiledGlobs::try_from(spec.features.as_slice())?,
            apps: CompiledGlobs::try_from(spec.apps.as_slice())?,
            drivers: CompiledGlobs::try_from(spec.drivers.as_slice())?,
            has_any_pattern,
        })
    }
}

pub(super) struct CompiledGlobs {
    include: GlobSet,
    exclude: GlobSet,
    has_exclude: bool,
}

impl TryFrom<&[String]> for CompiledGlobs {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(patterns: &[String]) -> DxResult<Self> {
        let mut include = GlobSetBuilder::new();
        let mut exclude = GlobSetBuilder::new();
        let mut has_exclude = false;
        for raw in patterns {
            let trimmed = raw.trim().trim_end_matches('/');
            let (negated, pattern) = match trimmed.strip_prefix('!') {
                Some(rest) => (true, rest.trim().trim_end_matches('/')),
                None => (false, trimmed),
            };
            if pattern.is_empty() {
                return Err("Glob pattern must not be empty".into());
            }
            let target = if negated {
                has_exclude = true;
                &mut exclude
            } else {
                &mut include
            };
            target.add(Glob::new(pattern)?);
            if !pattern.ends_with("/**") {
                target.add(Glob::new(&format!("{pattern}/**"))?);
            }
        }
        Ok(Self {
            include: include.build()?,
            exclude: exclude.build()?,
            has_exclude,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct GlobMatch<'a>(pub(super) &'a CompiledGlobs, pub(super) &'a str);

impl From<GlobMatch<'_>> for bool {
    fn from(GlobMatch(globs, path): GlobMatch<'_>) -> Self {
        globs.include.is_match(path) && !(globs.has_exclude && globs.exclude.is_match(path))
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
                    LayerKind::Sdk => bool::from(GlobMatch(&matcher.sdk, &normalized)),
                    LayerKind::Features => bool::from(GlobMatch(&matcher.features, &normalized)),
                    LayerKind::Apps => bool::from(GlobMatch(&matcher.apps, &normalized)),
                    LayerKind::Drivers => bool::from(GlobMatch(&matcher.drivers, &normalized)),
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
    include: CompiledGlobs,
    exclude: CompiledGlobs,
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
            include: CompiledGlobs::try_from(crate_globs)?,
            exclude: CompiledGlobs::try_from(exclude_globs)?,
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
        if scope.has_exclude && bool::from(GlobMatch(&scope.exclude, &normalized)) {
            return false;
        }
        if !scope.has_include && scope.layers.is_empty() {
            return bool::from(LayerMatch::Any(&scope.matcher, &normalized, &[]));
        }
        let glob_hit = scope.has_include && bool::from(GlobMatch(&scope.include, &normalized));
        let layer_hit = !scope.layers.is_empty()
            && bool::from(LayerMatch::Any(&scope.matcher, &normalized, &scope.layers));
        glob_hit || layer_hit
    }
}
