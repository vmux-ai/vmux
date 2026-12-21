use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::driver::fs::DxFsIo;

pub use forbid_deps::ForbidDepsScanner;
#[cfg(any(feature = "ci-syntax", test))]
pub use plugin_bootstrap::PluginBootstrapScanner;
pub use ratchet::{
    BaselineSet, Ratchet, RatchetConfig, RatchetOutcome, RatchetViolation, RatchetViolationKind,
};
pub use spec::{ArchitectureSpec, ForbidDepsRule, LayerKind, LayerMatcher, LayerSpec, RuleSpec};

mod forbid_deps;
#[cfg(any(feature = "ci-syntax", test))]
mod plugin_bootstrap;
mod ratchet;
mod spec;
#[cfg(test)]
mod tests;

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
        let source = DxFsIo::read_to_string(&manifest_path)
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
        let mut outcomes = Vec::new();
        let dep_scanner = ForbidDepsScanner::new(&self.root, &self.spec.layers)?;
        for rule in &self.spec.forbid_deps {
            let ratchet = self.build_ratchet(&rule.rule_id, rule.baseline.as_deref(), rule.retired);
            let current = dep_scanner.scan(rule)?;
            outcomes.push(ratchet.evaluate_workspace(&self.root, |_| current));
        }
        for rule in &self.spec.rules {
            outcomes.push(self.run_rule(rule)?);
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
        match &self.base_ref {
            Some(reference) => ratchet.with_base_ref(reference.clone()),
            None => ratchet,
        }
    }

    fn run_rule(&self, rule: &RuleSpec) -> Result<RatchetOutcome> {
        let ratchet = self.build_ratchet(&rule.rule_id, rule.baseline.as_deref(), rule.retired);
        match rule.rule_id.as_str() {
            "plugin_bootstrap" => self.run_plugin_bootstrap(rule, &ratchet),
            other => Err(format!("Unknown built-in architecture rule `{other}`").into()),
        }
    }

    #[cfg(any(feature = "ci-syntax", test))]
    fn run_plugin_bootstrap(&self, rule: &RuleSpec, ratchet: &Ratchet) -> Result<RatchetOutcome> {
        let scanner = PluginBootstrapScanner::new(&self.root, &self.spec.layers, &rule.layers)?;
        Ok(ratchet.evaluate_workspace_counts(&self.root, |_| scanner.scan()))
    }

    #[cfg(not(any(feature = "ci-syntax", test)))]
    fn run_plugin_bootstrap(&self, _rule: &RuleSpec, _ratchet: &Ratchet) -> Result<RatchetOutcome> {
        Err("Built-in rule `plugin_bootstrap` requires the `ci-syntax` feature on `vmux_dx`".into())
    }
}
