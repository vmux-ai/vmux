use std::collections::BTreeSet;
use std::error::Error;
use std::str::FromStr;

use ron::extensions::Extensions;
use serde::{Deserialize, Serialize};

use crate::Result as DxResult;

pub use super::scope::LayerMatcher;
pub(super) use super::scope::{CompiledGlobs, PathScope};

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
        if spec.baselines_dir.starts_with('/') || spec.baselines_dir.contains("..") {
            return Err(format!(
                "Invalid baselines_dir {:?}: must be a safe relative path",
                spec.baselines_dir
            ));
        }
        LayerMatcher::try_from(&spec.layers).map_err(|error| error.to_string())?;
        let mut seen_ids = BTreeSet::new();
        for rule in &spec.rules {
            ValidatedRule::try_from((rule, &mut seen_ids)).map_err(|error| error.to_string())?;
        }
        for rule in &spec.forbid_deps {
            ValidatedRule::try_from((rule, &mut seen_ids)).map_err(|error| error.to_string())?;
        }
        for rule in &spec.architecture_rules {
            ValidatedRule::try_from((rule, &mut seen_ids)).map_err(|error| error.to_string())?;
        }
        Ok(spec)
    }
}

impl ArchitectureSpec {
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

impl ForbidCfgFeaturesRule {
    pub fn checks_manifests(&self) -> bool {
        self.check_manifests || !self.check_sources
    }

    pub fn checks_sources(&self) -> bool {
        self.check_sources || !self.check_manifests
    }
}

impl ForbidInventoryRule {
    pub fn checks_manifests(&self) -> bool {
        self.check_manifests || !self.check_sources
    }

    pub fn checks_sources(&self) -> bool {
        self.check_sources || !self.check_manifests
    }
}

struct ValidRuleHeader;

impl<'a> TryFrom<(&'a str, Option<&'a str>, &mut BTreeSet<&'a str>)> for ValidRuleHeader {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule_id, baseline, seen_ids): (&'a str, Option<&'a str>, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        if rule_id.trim().is_empty() {
            return Err("Rule entry must declare a non-empty rule_id".into());
        }
        if !seen_ids.insert(rule_id) {
            return Err(format!("Duplicate rule_id `{rule_id}` in architecture.ron").into());
        }
        if let Some(baseline) = baseline
            && (baseline.trim().is_empty() || baseline.starts_with('/') || baseline.contains(".."))
        {
            return Err(format!("Rule `{rule_id}` has invalid baseline path {baseline:?}").into());
        }
        Ok(Self)
    }
}

struct ValidatedRule;

impl<'a> TryFrom<(&'a RuleSpec, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((rule, seen_ids): (&'a RuleSpec, &mut BTreeSet<&'a str>)) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        CompiledGlobs::try_from(rule.crate_globs.as_slice())?;
        CompiledGlobs::try_from(rule.exclude_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a ForbidDepsRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((rule, seen_ids): (&'a ForbidDepsRule, &mut BTreeSet<&'a str>)) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        if rule.deny_crates.is_empty() && rule.deny_layers.is_empty() && rule.deny_globs.is_empty()
        {
            return Err(format!(
                "forbid_deps rule `{}` must declare deny_crates, deny_layers, or deny_globs",
                rule.rule_id
            )
            .into());
        }
        if rule.deny_crates.iter().any(|name| name.trim().is_empty())
            || rule.from_crates.iter().any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "forbid_deps rule `{}` contains an empty crate name",
                rule.rule_id
            )
            .into());
        }
        CompiledGlobs::try_from(rule.from_globs.as_slice())?;
        CompiledGlobs::try_from(rule.deny_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a ForbidCfgFeaturesRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule, seen_ids): (&'a ForbidCfgFeaturesRule, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        if rule.forbid_features.is_empty()
            || rule
                .forbid_features
                .iter()
                .any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "ForbidCfgFeatures rule `{}` must declare non-empty forbid_features",
                rule.rule_id
            )
            .into());
        }
        CompiledGlobs::try_from(rule.crate_globs.as_slice())?;
        CompiledGlobs::try_from(rule.exclude_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a ForbidBuildScriptCfgsRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule, seen_ids): (&'a ForbidBuildScriptCfgsRule, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        if rule.forbid_cfgs.is_empty() || rule.forbid_cfgs.iter().any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "ForbidBuildScriptCfgs rule `{}` must declare non-empty forbid_cfgs",
                rule.rule_id
            )
            .into());
        }
        CompiledGlobs::try_from(rule.crate_globs.as_slice())?;
        CompiledGlobs::try_from(rule.exclude_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a CrossCrateSystemSetsRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule, seen_ids): (&'a CrossCrateSystemSetsRule, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        if rule
            .allow_target_crates
            .iter()
            .any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "CrossCrateSystemSets rule `{}` contains an empty allow_target_crates entry",
                rule.rule_id
            )
            .into());
        }
        CompiledGlobs::try_from(rule.crate_globs.as_slice())?;
        CompiledGlobs::try_from(rule.exclude_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a EntityRelationshipRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule, seen_ids): (&'a EntityRelationshipRule, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        if rule
            .forbidden_field_names
            .iter()
            .chain(&rule.forbidden_field_suffixes)
            .chain(&rule.forbidden_type_names)
            .chain(&rule.exempt_derives)
            .any(|name| name.trim().is_empty())
        {
            return Err(format!(
                "EntityRelationships rule `{}` contains an empty field, suffix, type, or derive name",
                rule.rule_id
            )
            .into());
        }
        CompiledGlobs::try_from(rule.crate_globs.as_slice())?;
        CompiledGlobs::try_from(rule.exclude_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a ResourceHygieneRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule, seen_ids): (&'a ResourceHygieneRule, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        if rule.allowlist.iter().any(|entry| entry.trim().is_empty()) {
            return Err(format!(
                "ResourceHygiene rule `{}` contains an empty allowlist entry",
                rule.rule_id
            )
            .into());
        }
        CompiledGlobs::try_from(rule.crate_globs.as_slice())?;
        CompiledGlobs::try_from(rule.exclude_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a ForbidInventoryRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule, seen_ids): (&'a ForbidInventoryRule, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        ValidRuleHeader::try_from((rule.rule_id.as_str(), rule.baseline.as_deref(), seen_ids))?;
        CompiledGlobs::try_from(rule.crate_globs.as_slice())?;
        CompiledGlobs::try_from(rule.exclude_globs.as_slice())?;
        Ok(Self)
    }
}

impl<'a> TryFrom<(&'a ArchitectureRule, &mut BTreeSet<&'a str>)> for ValidatedRule {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (rule, seen_ids): (&'a ArchitectureRule, &mut BTreeSet<&'a str>),
    ) -> DxResult<Self> {
        match rule {
            ArchitectureRule::ForbidDeps(rule) => Self::try_from((rule, seen_ids)),
            ArchitectureRule::PluginBootstrap(rule) => Self::try_from((rule, seen_ids)),
            ArchitectureRule::ForbidCfgFeatures(rule) => Self::try_from((rule, seen_ids)),
            ArchitectureRule::ForbidBuildScriptCfgs(rule) => Self::try_from((rule, seen_ids)),
            ArchitectureRule::CrossCrateSystemSets(rule) => Self::try_from((rule, seen_ids)),
            ArchitectureRule::EntityRelationships(rule) => Self::try_from((rule, seen_ids)),
            ArchitectureRule::ResourceHygiene(rule) => Self::try_from((rule, seen_ids)),
            ArchitectureRule::ForbidInventory(rule) => Self::try_from((rule, seen_ids)),
        }
    }
}
