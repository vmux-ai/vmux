#[cfg(not(any(feature = "ci-syntax", test)))]
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Result;

#[cfg(any(feature = "ci-syntax", test))]
pub use cross_crate_system_sets::CrossCrateSystemSetsScanner;
#[cfg(any(feature = "ci-syntax", test))]
pub use entity_relationships::EntityRelationshipsScanner;
pub use forbid_build_script_cfgs::ForbidBuildScriptCfgsScanner;
pub use forbid_cfg_features::ForbidCfgFeaturesScanner;
pub use forbid_deps::ForbidDepsScanner;
pub use forbid_inventory::{ForbidInventoryScanner, InventoryUsageCounts};
#[cfg(any(feature = "ci-syntax", test))]
pub use plugin_bootstrap::PluginBootstrapScanner;
pub use ratchet::{
    BaselineCounts, BaselineSet, Ratchet, RatchetConfig, RatchetOutcome, RatchetViolation,
    RatchetViolationKind,
};
#[cfg(any(feature = "ci-syntax", test))]
pub use resource_hygiene::ResourceHygieneScanner;
pub use spec::{
    ArchitectureRule, ArchitectureSpec, CrossCrateSystemSetsRule, EntityRelationshipRule,
    ForbidBuildScriptCfgsRule, ForbidCfgFeaturesRule, ForbidDepsRule, ForbidInventoryRule,
    LayerKind, LayerMatcher, LayerSpec, ResourceHygieneRule, RuleSpec,
};

#[cfg(any(feature = "ci-syntax", test))]
mod cross_crate_system_sets;
#[cfg(any(feature = "ci-syntax", test))]
mod entity_relationships;
mod forbid_build_script_cfgs;
mod forbid_cfg_features;
mod forbid_deps;
mod forbid_inventory;
#[cfg(any(feature = "ci-syntax", test))]
mod plugin_bootstrap;
mod ratchet;
#[cfg(any(feature = "ci-syntax", test))]
mod resource_hygiene;
mod scope;
mod spec;
#[cfg(any(feature = "ci-syntax", test))]
mod syntax;
#[cfg(test)]
mod tests;
mod walk;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    pub outcomes: Vec<RatchetOutcome>,
}

impl AuditReport {
    pub fn is_ok(&self) -> bool {
        self.outcomes.iter().all(RatchetOutcome::is_ok)
    }

    pub fn violations(&self) -> Vec<&RatchetViolation> {
        let mut items = Vec::new();
        for outcome in &self.outcomes {
            items.extend(outcome.violations.iter());
        }
        items
    }

    pub fn format_summary(&self) -> String {
        let mut lines = Vec::new();
        for outcome in &self.outcomes {
            for violation in &outcome.violations {
                lines.push(format!(
                    "[{}] {}: {}",
                    violation.rule_id, violation.key, violation.detail
                ));
            }
        }
        lines.join("\n")
    }
}

pub struct WorkspaceAuditor {
    root: PathBuf,
    spec: ArchitectureSpec,
    base_ref: Option<String>,
}

impl WorkspaceAuditor {
    pub fn load(root: &Path) -> Result<Self> {
        let manifest_path = root.join("architecture.ron");
        let source = vmux_path::BoundedFile::read_following_symlinks_to_string(
            &manifest_path,
            16 * 1024 * 1024,
        )
        .map_err(|error| format!("Cannot read {}: {error}", manifest_path.display()))?;
        let spec = ArchitectureSpec::from_str(&source)
            .map_err(|error| format!("Invalid {}: {error}", manifest_path.display()))?;
        Self::new(root.to_path_buf(), spec)
    }

    pub fn new(root: PathBuf, spec: ArchitectureSpec) -> Result<Self> {
        spec.validate()?;
        Ok(Self {
            root,
            spec,
            base_ref: None,
        })
    }

    pub fn with_base_ref(mut self, base_ref: impl Into<String>) -> Self {
        self.base_ref = Some(base_ref.into());
        self
    }

    pub fn spec(&self) -> &ArchitectureSpec {
        &self.spec
    }

    pub fn verify_workspace(root: &Path) -> Result<AuditReport> {
        Self::load(root)?.verify()
    }

    pub fn verify(&self) -> Result<AuditReport> {
        let runner = RuleRunner {
            root: &self.root,
            spec: &self.spec,
            base_ref: self.base_ref.as_deref(),
        };
        runner.run_all()
    }
}

struct RuleRunner<'a> {
    root: &'a Path,
    spec: &'a ArchitectureSpec,
    base_ref: Option<&'a str>,
}

impl RuleRunner<'_> {
    fn run_all(&self) -> Result<AuditReport> {
        let mut outcomes = Vec::new();
        let dep_scanner = ForbidDepsScanner::new(self.root, &self.spec.layers)?;
        for rule in &self.spec.forbid_deps {
            outcomes.push(self.run_forbid_deps(&dep_scanner, rule)?);
        }
        for rule in &self.spec.rules {
            outcomes.push(self.run_legacy_rule(rule)?);
        }
        for rule in &self.spec.architecture_rules {
            outcomes.push(self.run_architecture_rule(&dep_scanner, rule)?);
        }
        Ok(AuditReport { outcomes })
    }

    fn build_ratchet(&self, rule_id: &str, baseline: Option<&str>, retired: bool) -> Ratchet {
        let baseline_rel_path = baseline.map(|file| self.spec.resolve_baseline_path(file));
        let ratchet = Ratchet::new(RatchetConfig {
            rule_id: rule_id.to_string(),
            baseline_rel_path,
            retired,
        });
        match self.base_ref {
            Some(reference) => ratchet.with_base_ref(reference),
            None => ratchet,
        }
    }

    fn run_forbid_deps(
        &self,
        dep_scanner: &ForbidDepsScanner<'_>,
        rule: &ForbidDepsRule,
    ) -> Result<RatchetOutcome> {
        let ratchet = self.build_ratchet(&rule.rule_id, rule.baseline.as_deref(), rule.retired);
        let current = dep_scanner.scan(rule)?;
        Ok(ratchet.evaluate_workspace(self.root, |_| current))
    }

    fn run_legacy_rule(&self, rule: &RuleSpec) -> Result<RatchetOutcome> {
        match rule.rule_id.as_str() {
            "plugin_bootstrap" => self.run_plugin_bootstrap(rule),
            other => Err(format!("Unknown built-in architecture rule `{other}`").into()),
        }
    }

    fn run_architecture_rule(
        &self,
        dep_scanner: &ForbidDepsScanner<'_>,
        rule: &ArchitectureRule,
    ) -> Result<RatchetOutcome> {
        match rule {
            ArchitectureRule::ForbidDeps(inner) => self.run_forbid_deps(dep_scanner, inner),
            ArchitectureRule::PluginBootstrap(inner) => self.run_plugin_bootstrap(inner),
            ArchitectureRule::ForbidCfgFeatures(inner) => {
                let ratchet =
                    self.build_ratchet(&inner.rule_id, inner.baseline.as_deref(), inner.retired);
                let scanner = ForbidCfgFeaturesScanner::new(self.root, &self.spec.layers, inner)?;
                let current = scanner.scan()?;
                Ok(ratchet.evaluate_counted_workspace(self.root, |_| current))
            }
            ArchitectureRule::ForbidBuildScriptCfgs(inner) => {
                let ratchet =
                    self.build_ratchet(&inner.rule_id, inner.baseline.as_deref(), inner.retired);
                let scanner =
                    ForbidBuildScriptCfgsScanner::new(self.root, &self.spec.layers, inner)?;
                Ok(ratchet.evaluate_workspace(self.root, |_| scanner.scan()))
            }
            ArchitectureRule::ForbidInventory(inner) => {
                let ratchet =
                    self.build_ratchet(&inner.rule_id, inner.baseline.as_deref(), inner.retired);
                let scanner = ForbidInventoryScanner::new(self.root, &self.spec.layers, inner)?;
                let current = scanner.scan()?;
                Ok(ratchet.evaluate_counted_workspace(self.root, |_| current))
            }
            ArchitectureRule::CrossCrateSystemSets(inner) => {
                let ratchet =
                    self.build_ratchet(&inner.rule_id, inner.baseline.as_deref(), inner.retired);
                SyntaxRuleDispatch::new(self.root, &self.spec.layers)
                    .run_architecture_rule(rule, &ratchet)
            }
            ArchitectureRule::EntityRelationships(inner) => {
                let ratchet =
                    self.build_ratchet(&inner.rule_id, inner.baseline.as_deref(), inner.retired);
                SyntaxRuleDispatch::new(self.root, &self.spec.layers)
                    .run_architecture_rule(rule, &ratchet)
            }
            ArchitectureRule::ResourceHygiene(inner) => {
                let ratchet =
                    self.build_ratchet(&inner.rule_id, inner.baseline.as_deref(), inner.retired);
                SyntaxRuleDispatch::new(self.root, &self.spec.layers)
                    .run_architecture_rule(rule, &ratchet)
            }
        }
    }

    fn run_plugin_bootstrap(&self, rule: &RuleSpec) -> Result<RatchetOutcome> {
        let ratchet = self.build_ratchet(&rule.rule_id, rule.baseline.as_deref(), rule.retired);
        SyntaxRuleDispatch::new(self.root, &self.spec.layers).run_plugin_bootstrap(rule, &ratchet)
    }
}

struct SyntaxRuleDispatch<'a> {
    #[cfg(any(feature = "ci-syntax", test))]
    root: &'a Path,
    #[cfg(any(feature = "ci-syntax", test))]
    layers: &'a LayerSpec,
    #[cfg(not(any(feature = "ci-syntax", test)))]
    _marker: PhantomData<&'a ()>,
}

impl<'a> SyntaxRuleDispatch<'a> {
    fn new(root: &'a Path, layers: &'a LayerSpec) -> Self {
        #[cfg(any(feature = "ci-syntax", test))]
        {
            Self { root, layers }
        }
        #[cfg(not(any(feature = "ci-syntax", test)))]
        {
            let _ = (root, layers);
            Self {
                _marker: PhantomData,
            }
        }
    }

    #[cfg(any(feature = "ci-syntax", test))]
    fn run_plugin_bootstrap(&self, rule: &RuleSpec, ratchet: &Ratchet) -> Result<RatchetOutcome> {
        let scanner = PluginBootstrapScanner::from_rule(self.root, self.layers, rule)?;
        Ok(ratchet.evaluate_workspace_counts(self.root, |_| scanner.scan()))
    }

    #[cfg(not(any(feature = "ci-syntax", test)))]
    fn run_plugin_bootstrap(&self, _rule: &RuleSpec, _ratchet: &Ratchet) -> Result<RatchetOutcome> {
        Err("Built-in rule `plugin_bootstrap` requires the `ci-syntax` feature on `vmux_dx`".into())
    }

    #[cfg(any(feature = "ci-syntax", test))]
    fn run_architecture_rule(
        &self,
        rule: &ArchitectureRule,
        ratchet: &Ratchet,
    ) -> Result<RatchetOutcome> {
        match rule {
            ArchitectureRule::CrossCrateSystemSets(inner) => {
                let scanner = CrossCrateSystemSetsScanner::new(self.root, self.layers, inner)?;
                Ok(ratchet.evaluate_workspace(self.root, |_| scanner.scan()))
            }
            ArchitectureRule::EntityRelationships(inner) => {
                let scanner = EntityRelationshipsScanner::new(self.root, self.layers, inner)?;
                Ok(ratchet.evaluate_workspace(self.root, |_| scanner.scan()))
            }
            ArchitectureRule::ResourceHygiene(inner) => {
                let scanner = ResourceHygieneScanner::new(self.root, self.layers, inner)?;
                Ok(ratchet.evaluate_workspace(self.root, |_| scanner.scan()))
            }
            _ => Err("Unsupported syntax architecture rule".into()),
        }
    }

    #[cfg(not(any(feature = "ci-syntax", test)))]
    fn run_architecture_rule(
        &self,
        rule: &ArchitectureRule,
        _ratchet: &Ratchet,
    ) -> Result<RatchetOutcome> {
        let name = match rule {
            ArchitectureRule::CrossCrateSystemSets(_) => "CrossCrateSystemSets",
            ArchitectureRule::EntityRelationships(_) => "EntityRelationships",
            ArchitectureRule::ResourceHygiene(_) => "ResourceHygiene",
            _ => "Syntax",
        };
        Err(format!("Rule `{name}` requires the `ci-syntax` feature on `vmux_dx`").into())
    }
}
