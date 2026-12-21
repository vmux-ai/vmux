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

impl LayerMatcher {
    pub fn new(spec: &LayerSpec) -> DxResult<Self> {
        let has_any_pattern = !spec.sdk.is_empty()
            || !spec.features.is_empty()
            || !spec.apps.is_empty()
            || !spec.drivers.is_empty();
        Ok(Self {
            sdk: Self::compile_globs(&spec.sdk)?,
            features: Self::compile_globs(&spec.features)?,
            apps: Self::compile_globs(&spec.apps)?,
            drivers: Self::compile_globs(&spec.drivers)?,
            has_any_pattern,
        })
    }

    pub fn matches_layer(&self, rel_path: &str, layer: LayerKind) -> bool {
        let normalized = rel_path.replace('\\', "/");
        match layer {
            LayerKind::Sdk => self.sdk.is_match(&normalized),
            LayerKind::Features => self.features.is_match(&normalized),
            LayerKind::Apps => self.apps.is_match(&normalized),
            LayerKind::Drivers => self.drivers.is_match(&normalized),
        }
    }

    pub fn matches_any(&self, rel_path: &str, layers: &[LayerKind]) -> bool {
        if layers.is_empty() {
            if !self.has_any_pattern {
                return true;
            }
            return [
                LayerKind::Sdk,
                LayerKind::Features,
                LayerKind::Apps,
                LayerKind::Drivers,
            ]
            .into_iter()
            .any(|layer| self.matches_layer(rel_path, layer));
        }
        layers
            .iter()
            .any(|layer| self.matches_layer(rel_path, *layer))
    }

    pub(super) fn compile_globs(patterns: &[String]) -> DxResult<GlobSet> {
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
        Ok(builder.build()?)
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

impl PathScope {
    pub(super) fn new(
        layer_spec: &LayerSpec,
        crate_globs: &[String],
        layers: &[LayerKind],
        exclude_globs: &[String],
    ) -> DxResult<Self> {
        Ok(Self {
            matcher: LayerMatcher::new(layer_spec)?,
            include: LayerMatcher::compile_globs(crate_globs)?,
            exclude: LayerMatcher::compile_globs(exclude_globs)?,
            layers: layers.to_vec(),
            has_include: !crate_globs.is_empty(),
            has_exclude: !exclude_globs.is_empty(),
        })
    }

    pub(super) fn matches(&self, rel_path: &str) -> bool {
        let normalized = rel_path.replace('\\', "/");
        if self.has_exclude && self.exclude.is_match(&normalized) {
            return false;
        }
        if !self.has_include && self.layers.is_empty() {
            return self.matcher.matches_any(&normalized, &[]);
        }
        let glob_hit = self.has_include && self.include.is_match(&normalized);
        let layer_hit =
            !self.layers.is_empty() && self.matcher.matches_any(&normalized, &self.layers);
        glob_hit || layer_hit
    }
}
