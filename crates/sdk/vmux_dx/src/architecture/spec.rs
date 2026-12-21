use std::collections::BTreeSet;
use std::str::FromStr;

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

use crate::Result as DxResult;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ArchitectureSpec {
    pub layers: LayerSpec,
    pub baselines_dir: String,
    pub rules: Vec<RuleSpec>,
    pub forbid_deps: Vec<ForbidDepsRule>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct LayerSpec {
    pub sdk: Vec<String>,
    pub features: Vec<String>,
    pub apps: Vec<String>,
    pub drivers: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LayerKind {
    Sdk,
    Features,
    Apps,
    Drivers,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RuleSpec {
    pub rule_id: String,
    pub baseline: Option<String>,
    pub retired: bool,
    pub layers: Vec<LayerKind>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ForbidDepsRule {
    pub rule_id: String,
    pub from_crate: Option<String>,
    pub from_layer: Option<LayerKind>,
    pub deny_crates: Vec<String>,
    pub allow_optional: bool,
    pub baseline: Option<String>,
    pub retired: bool,
}

impl FromStr for ArchitectureSpec {
    type Err = String;

    fn from_str(source: &str) -> std::result::Result<Self, Self::Err> {
        let spec: Self = ron::from_str(source).map_err(|error| error.to_string())?;
        spec.validate().map_err(|error| error.to_string())?;
        Ok(spec)
    }
}

impl ArchitectureSpec {
    pub fn validate(&self) -> DxResult<()> {
        if self.baselines_dir.starts_with('/') || self.baselines_dir.contains("..") {
            return Err(format!(
                "Invalid baselines_dir {:?}: must be a safe relative path",
                self.baselines_dir
            )
            .into());
        }
        LayerMatcher::new(&self.layers)?;
        let mut seen_ids = BTreeSet::new();
        for rule in &self.rules {
            if rule.rule_id.trim().is_empty() {
                return Err("Rule entry must declare a non-empty rule_id".into());
            }
            if !seen_ids.insert(rule.rule_id.as_str()) {
                return Err(
                    format!("Duplicate rule_id `{}` in architecture.ron", rule.rule_id).into(),
                );
            }
            if let Some(baseline) = &rule.baseline
                && (baseline.trim().is_empty()
                    || baseline.starts_with('/')
                    || baseline.contains(".."))
            {
                return Err(format!(
                    "Rule `{}` has invalid baseline path {:?}",
                    rule.rule_id, baseline
                )
                .into());
            }
        }
        for rule in &self.forbid_deps {
            if rule.rule_id.trim().is_empty() {
                return Err("forbid_deps entry must declare a non-empty rule_id".into());
            }
            if !seen_ids.insert(rule.rule_id.as_str()) {
                return Err(
                    format!("Duplicate rule_id `{}` in architecture.ron", rule.rule_id).into(),
                );
            }
            if rule.deny_crates.is_empty()
                || rule.deny_crates.iter().any(|name| name.trim().is_empty())
            {
                return Err(format!(
                    "forbid_deps rule `{}` must declare non-empty deny_crates",
                    rule.rule_id
                )
                .into());
            }
            if let Some(baseline) = &rule.baseline
                && (baseline.trim().is_empty()
                    || baseline.starts_with('/')
                    || baseline.contains(".."))
            {
                return Err(format!(
                    "forbid_deps rule `{}` has invalid baseline path {:?}",
                    rule.rule_id, baseline
                )
                .into());
            }
        }
        Ok(())
    }

    pub fn resolve_baseline_path(&self, file: &str) -> String {
        let dir = self.baselines_dir.trim().trim_end_matches('/');
        let file = file.trim().trim_start_matches('/');
        if dir.is_empty() {
            file.to_string()
        } else {
            format!("{dir}/{file}")
        }
    }
}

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
            sdk: Self::compile(&spec.sdk)?,
            features: Self::compile(&spec.features)?,
            apps: Self::compile(&spec.apps)?,
            drivers: Self::compile(&spec.drivers)?,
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

    fn compile(patterns: &[String]) -> DxResult<GlobSet> {
        let mut builder = GlobSetBuilder::new();
        for raw in patterns {
            let trimmed = raw.trim().trim_end_matches('/');
            if trimmed.is_empty() {
                return Err("Layer pattern must not be empty".into());
            }
            builder.add(Glob::new(trimmed)?);
            if !trimmed.ends_with("/**") {
                builder.add(Glob::new(&format!("{trimmed}/**"))?);
            }
        }
        Ok(builder.build()?)
    }
}
