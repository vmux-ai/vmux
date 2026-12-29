use std::collections::BTreeSet;
use std::str::FromStr;

use ron::extensions::Extensions;
use serde::{Deserialize, Serialize};

use crate::Result as DxResult;

pub use super::scope::LayerMatcher;
pub(super) use super::scope::PathScope;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ArchitectureSpec {
    pub layers: LayerSpec,
    pub baselines_dir: String,
    pub rules: Vec<RuleSpec>,
    pub forbid_deps: Vec<ForbidDepsRule>,
    pub architecture_rules: Vec<ArchitectureRule>,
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
    pub crate_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ForbidDepsRule {
    pub rule_id: String,
    pub from_crate: Option<String>,
    pub from_crates: Vec<String>,
    pub from_layer: Option<LayerKind>,
    pub from_globs: Vec<String>,
    pub deny_crates: Vec<String>,
    pub deny_layers: Vec<LayerKind>,
    pub deny_globs: Vec<String>,
    pub allow_optional: bool,
    pub baseline: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ForbidCfgFeaturesRule {
    pub rule_id: String,
    pub crate_globs: Vec<String>,
    pub layers: Vec<LayerKind>,
    pub exclude_globs: Vec<String>,
    pub forbid_features: Vec<String>,
    pub check_manifests: bool,
    pub check_sources: bool,
    pub baseline: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ForbidBuildScriptCfgsRule {
    pub rule_id: String,
    pub crate_globs: Vec<String>,
    pub layers: Vec<LayerKind>,
    pub exclude_globs: Vec<String>,
    pub forbid_cfgs: Vec<String>,
    pub baseline: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CrossCrateSystemSetsRule {
    pub rule_id: String,
    pub crate_globs: Vec<String>,
    pub layers: Vec<LayerKind>,
    pub exclude_globs: Vec<String>,
    pub allow_target_crates: Vec<String>,
    pub baseline: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct EntityRelationshipRule {
    pub rule_id: String,
    pub crate_globs: Vec<String>,
    pub layers: Vec<LayerKind>,
    pub exclude_globs: Vec<String>,
    pub forbidden_field_names: Vec<String>,
    pub forbidden_field_suffixes: Vec<String>,
    pub forbidden_type_names: Vec<String>,
    pub exempt_derives: Vec<String>,
    pub baseline: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceHygieneRule {
    pub rule_id: String,
    pub crate_globs: Vec<String>,
    pub layers: Vec<LayerKind>,
    pub exclude_globs: Vec<String>,
    pub allowlist: Vec<String>,
    pub baseline: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ForbidInventoryRule {
    pub rule_id: String,
    pub crate_globs: Vec<String>,
    pub layers: Vec<LayerKind>,
    pub exclude_globs: Vec<String>,
    pub check_manifests: bool,
    pub check_sources: bool,
    pub baseline: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub enum ArchitectureRule {
    ForbidDeps(ForbidDepsRule),
    PluginBootstrap(RuleSpec),
    ForbidCfgFeatures(ForbidCfgFeaturesRule),
    ForbidBuildScriptCfgs(ForbidBuildScriptCfgsRule),
    CrossCrateSystemSets(CrossCrateSystemSetsRule),
    EntityRelationships(EntityRelationshipRule),
    ResourceHygiene(ResourceHygieneRule),
    ForbidInventory(ForbidInventoryRule),
}

impl FromStr for ArchitectureSpec {
    type Err = String;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        let spec: Self = ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(source)
            .map_err(|error| error.to_string())?;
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
            rule.validate(&mut seen_ids)?;
        }
        for rule in &self.forbid_deps {
            rule.validate(&mut seen_ids)?;
        }
        for rule in &self.architecture_rules {
            rule.validate(&mut seen_ids)?;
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

impl RuleSpec {
    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        LayerMatcher::compile_globs(&self.crate_globs)?;
        LayerMatcher::compile_globs(&self.exclude_globs)?;
        Ok(())
    }
}

impl ForbidDepsRule {
    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        if self.deny_crates.is_empty() && self.deny_layers.is_empty() && self.deny_globs.is_empty()
        {
            return Err(format!(
                "forbid_deps rule `{}` must declare deny_crates, deny_layers, or deny_globs",
                self.rule_id
            )
            .into());
        }
        if self.deny_crates.iter().any(|name| name.trim().is_empty())
            || self.from_crates.iter().any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "forbid_deps rule `{}` contains an empty crate name",
                self.rule_id
            )
            .into());
        }
        LayerMatcher::compile_globs(&self.from_globs)?;
        LayerMatcher::compile_globs(&self.deny_globs)?;
        Ok(())
    }
}

impl ForbidCfgFeaturesRule {
    pub fn checks_manifests(&self) -> bool {
        self.check_manifests || !self.check_sources
    }

    pub fn checks_sources(&self) -> bool {
        self.check_sources || !self.check_manifests
    }

    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        if self.forbid_features.is_empty()
            || self
                .forbid_features
                .iter()
                .any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "ForbidCfgFeatures rule `{}` must declare non-empty forbid_features",
                self.rule_id
            )
            .into());
        }
        LayerMatcher::compile_globs(&self.crate_globs)?;
        LayerMatcher::compile_globs(&self.exclude_globs)?;
        Ok(())
    }
}

impl ForbidBuildScriptCfgsRule {
    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        if self.forbid_cfgs.is_empty() || self.forbid_cfgs.iter().any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "ForbidBuildScriptCfgs rule `{}` must declare non-empty forbid_cfgs",
                self.rule_id
            )
            .into());
        }
        LayerMatcher::compile_globs(&self.crate_globs)?;
        LayerMatcher::compile_globs(&self.exclude_globs)?;
        Ok(())
    }
}

impl CrossCrateSystemSetsRule {
    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        if self
            .allow_target_crates
            .iter()
            .any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "CrossCrateSystemSets rule `{}` contains an empty allow_target_crates entry",
                self.rule_id
            )
            .into());
        }
        LayerMatcher::compile_globs(&self.crate_globs)?;
        LayerMatcher::compile_globs(&self.exclude_globs)?;
        Ok(())
    }
}

impl EntityRelationshipRule {
    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        if self
            .forbidden_field_names
            .iter()
            .chain(&self.forbidden_field_suffixes)
            .chain(&self.forbidden_type_names)
            .chain(&self.exempt_derives)
            .any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "EntityRelationships rule `{}` contains an empty field, suffix, type, or derive name",
                self.rule_id
            )
            .into());
        }
        LayerMatcher::compile_globs(&self.crate_globs)?;
        LayerMatcher::compile_globs(&self.exclude_globs)?;
        Ok(())
    }
}

impl ResourceHygieneRule {
    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        if self.allowlist.iter().any(|entry| entry.trim().is_empty()) {
            return Err(format!(
                "ResourceHygiene rule `{}` contains an empty allowlist entry",
                self.rule_id
            )
            .into());
        }
        LayerMatcher::compile_globs(&self.crate_globs)?;
        LayerMatcher::compile_globs(&self.exclude_globs)?;
        Ok(())
    }
}

impl ForbidInventoryRule {
    pub fn checks_manifests(&self) -> bool {
        self.check_manifests || !self.check_sources
    }

    pub fn checks_sources(&self) -> bool {
        self.check_sources || !self.check_manifests
    }

    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        RuleValidator::new(&self.rule_id, self.baseline.as_deref())
            .check_id_and_baseline(seen_ids)?;
        LayerMatcher::compile_globs(&self.crate_globs)?;
        LayerMatcher::compile_globs(&self.exclude_globs)?;
        Ok(())
    }
}

impl ArchitectureRule {
    fn validate<'a>(&'a self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        match self {
            Self::ForbidDeps(rule) => rule.validate(seen_ids),
            Self::PluginBootstrap(rule) => rule.validate(seen_ids),
            Self::ForbidCfgFeatures(rule) => rule.validate(seen_ids),
            Self::ForbidBuildScriptCfgs(rule) => rule.validate(seen_ids),
            Self::CrossCrateSystemSets(rule) => rule.validate(seen_ids),
            Self::EntityRelationships(rule) => rule.validate(seen_ids),
            Self::ResourceHygiene(rule) => rule.validate(seen_ids),
            Self::ForbidInventory(rule) => rule.validate(seen_ids),
        }
    }
}

struct RuleValidator<'a> {
    rule_id: &'a str,
    baseline: Option<&'a str>,
}

impl<'a> RuleValidator<'a> {
    fn new(rule_id: &'a str, baseline: Option<&'a str>) -> Self {
        Self { rule_id, baseline }
    }

    fn check_id_and_baseline(&self, seen_ids: &mut BTreeSet<&'a str>) -> DxResult<()> {
        if self.rule_id.trim().is_empty() {
            return Err("Rule entry must declare a non-empty rule_id".into());
        }
        if !seen_ids.insert(self.rule_id) {
            return Err(format!("Duplicate rule_id `{}` in architecture.ron", self.rule_id).into());
        }
        if let Some(baseline) = self.baseline
            && (baseline.trim().is_empty() || baseline.starts_with('/') || baseline.contains(".."))
        {
            return Err(format!(
                "Rule `{}` has invalid baseline path {:?}",
                self.rule_id, baseline
            )
            .into());
        }
        Ok(())
    }
}
