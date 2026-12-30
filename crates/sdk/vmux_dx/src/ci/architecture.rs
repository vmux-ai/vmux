use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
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
pub use forbid_deps::{ForbidDepsScan, ForbidDepsScanner};
pub use forbid_inventory::{ForbidInventoryScanner, InventoryUsageCounts};
#[cfg(any(feature = "ci-syntax", test))]
pub use plugin_bootstrap::PluginBootstrapScanner;
use ratchet::CountedWorkspaceOutcome;
#[cfg(any(feature = "ci-syntax", test))]
use ratchet::SetWorkspaceOutcome;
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

impl From<&AuditReport> for bool {
    fn from(report: &AuditReport) -> Self {
        report
            .outcomes
            .iter()
            .all(|outcome| outcome.violations.is_empty())
    }
}

impl<'a> From<&'a AuditReport> for Vec<&'a RatchetViolation> {
    fn from(report: &'a AuditReport) -> Self {
        let mut items = Vec::new();
        for outcome in &report.outcomes {
            items.extend(outcome.violations.iter());
        }
        items
    }
}

impl fmt::Display for AuditReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for outcome in &self.outcomes {
            for violation in &outcome.violations {
                if !first {
                    writeln!(f)?;
                }
                first = false;
                write!(
                    f,
                    "[{}] {}: {}",
                    violation.rule_id, violation.key, violation.detail
                )?;
            }
        }
        Ok(())
    }
}

pub struct WorkspaceAuditor {
    pub root: PathBuf,
    pub spec: ArchitectureSpec,
    pub base_ref: Option<String>,
}

impl TryFrom<&Path> for WorkspaceAuditor {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let manifest_path = root.join("architecture.ron");
        let source = vmux_path::BoundedFile::read_following_symlinks_to_string(
            &manifest_path,
            16 * 1024 * 1024,
        )
        .map_err(|error| format!("Cannot read {}: {error}", manifest_path.display()))?;
        let spec = ArchitectureSpec::from_str(&source)
            .map_err(|error| format!("Invalid {}: {error}", manifest_path.display()))?;
        Ok(Self {
            root: root.to_path_buf(),
            spec,
            base_ref: None,
        })
    }
}

impl TryFrom<(&Path, &str)> for WorkspaceAuditor {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, base_ref): (&Path, &str)) -> Result<Self> {
        let mut auditor = Self::try_from(root)?;
        auditor.base_ref = Some(base_ref.to_string());
        Ok(auditor)
    }
}

impl TryFrom<&Path> for AuditReport {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let auditor = WorkspaceAuditor::try_from(root)?;
        Self::try_from(&auditor)
    }
}

impl TryFrom<&WorkspaceAuditor> for AuditReport {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(auditor: &WorkspaceAuditor) -> Result<Self> {
        let mut outcomes = Vec::new();
        let dep_scanner =
            ForbidDepsScanner::try_from((auditor.root.as_path(), &auditor.spec.layers))?;
        for rule in &auditor.spec.forbid_deps {
            outcomes.push(RatchetOutcome::try_from((auditor, &dep_scanner, rule))?);
        }
        for rule in &auditor.spec.rules {
            let outcome = match rule.rule_id.as_str() {
                "plugin_bootstrap" => RatchetOutcome::try_from((auditor, rule))?,
                other => return Err(format!("Unknown built-in architecture rule `{other}`").into()),
            };
            outcomes.push(outcome);
        }
        for rule in &auditor.spec.architecture_rules {
            outcomes.push(RatchetOutcome::try_from((auditor, &dep_scanner, rule))?);
        }
        Ok(Self { outcomes })
    }
}

impl From<(&WorkspaceAuditor, &str, Option<&str>, bool)> for Ratchet {
    fn from(
        (auditor, rule_id, baseline, retired): (&WorkspaceAuditor, &str, Option<&str>, bool),
    ) -> Self {
        let baseline_rel_path = baseline.map(|file| {
            let dir = auditor.spec.baselines_dir.trim().trim_end_matches('/');
            let file = file.trim().trim_start_matches('/');
            if dir.is_empty() {
                file.to_string()
            } else {
                format!("{dir}/{file}")
            }
        });
        let config = RatchetConfig {
            rule_id: rule_id.to_string(),
            baseline_rel_path,
            retired,
        };
        Self::from((config, auditor.base_ref.as_deref()))
    }
}

impl TryFrom<(&WorkspaceAuditor, &ForbidDepsScanner<'_>, &ForbidDepsRule)> for RatchetOutcome {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (auditor, dep_scanner, rule): (&WorkspaceAuditor, &ForbidDepsScanner<'_>, &ForbidDepsRule),
    ) -> Result<Self> {
        let ratchet = Ratchet::from((
            auditor,
            rule.rule_id.as_str(),
            rule.baseline.as_deref(),
            rule.retired,
        ));
        let current = BTreeSet::try_from(ForbidDepsScan(dep_scanner, rule))?;
        Ok(RatchetOutcome::from((
            &ratchet,
            auditor.root.as_path(),
            &current,
        )))
    }
}

impl TryFrom<(&WorkspaceAuditor, &RuleSpec)> for RatchetOutcome {
    type Error = Box<dyn Error + Send + Sync>;

    #[cfg(any(feature = "ci-syntax", test))]
    fn try_from((auditor, rule): (&WorkspaceAuditor, &RuleSpec)) -> Result<Self> {
        let ratchet = Ratchet::from((
            auditor,
            rule.rule_id.as_str(),
            rule.baseline.as_deref(),
            rule.retired,
        ));
        let scanner =
            PluginBootstrapScanner::try_from((auditor.root.as_path(), &auditor.spec.layers, rule))?;
        let current = BTreeMap::from(&scanner);
        Ok(SetWorkspaceOutcome::from((&ratchet, auditor.root.as_path(), &current)).0)
    }

    #[cfg(not(any(feature = "ci-syntax", test)))]
    fn try_from((_auditor, _rule): (&WorkspaceAuditor, &RuleSpec)) -> Result<Self> {
        Err("Built-in rule `plugin_bootstrap` requires the `ci-syntax` feature on `vmux_dx`".into())
    }
}

impl TryFrom<(&WorkspaceAuditor, &ForbidDepsScanner<'_>, &ArchitectureRule)> for RatchetOutcome {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (auditor, dep_scanner, rule): (
            &WorkspaceAuditor,
            &ForbidDepsScanner<'_>,
            &ArchitectureRule,
        ),
    ) -> Result<Self> {
        match rule {
            ArchitectureRule::ForbidDeps(inner) => Self::try_from((auditor, dep_scanner, inner)),
            ArchitectureRule::PluginBootstrap(inner) => Self::try_from((auditor, inner)),
            ArchitectureRule::ForbidCfgFeatures(inner) => {
                let ratchet = Ratchet::from((
                    auditor,
                    inner.rule_id.as_str(),
                    inner.baseline.as_deref(),
                    inner.retired,
                ));
                let scanner = ForbidCfgFeaturesScanner::try_from((
                    auditor.root.as_path(),
                    &auditor.spec.layers,
                    inner,
                ))?;
                let current = BTreeMap::try_from(&scanner)?;
                Ok(CountedWorkspaceOutcome::from((&ratchet, auditor.root.as_path(), &current)).0)
            }
            ArchitectureRule::ForbidBuildScriptCfgs(inner) => {
                let ratchet = Ratchet::from((
                    auditor,
                    inner.rule_id.as_str(),
                    inner.baseline.as_deref(),
                    inner.retired,
                ));
                let scanner = ForbidBuildScriptCfgsScanner::try_from((
                    auditor.root.as_path(),
                    &auditor.spec.layers,
                    inner,
                ))?;
                Ok(RatchetOutcome::from((
                    &ratchet,
                    auditor.root.as_path(),
                    &BTreeSet::from(&scanner),
                )))
            }
            ArchitectureRule::ForbidInventory(inner) => {
                let ratchet = Ratchet::from((
                    auditor,
                    inner.rule_id.as_str(),
                    inner.baseline.as_deref(),
                    inner.retired,
                ));
                let scanner = ForbidInventoryScanner::try_from((
                    auditor.root.as_path(),
                    &auditor.spec.layers,
                    inner,
                ))?;
                let current = BTreeMap::try_from(&scanner)?;
                Ok(CountedWorkspaceOutcome::from((&ratchet, auditor.root.as_path(), &current)).0)
            }
            ArchitectureRule::CrossCrateSystemSets(inner) => {
                let ratchet = Ratchet::from((
                    auditor,
                    inner.rule_id.as_str(),
                    inner.baseline.as_deref(),
                    inner.retired,
                ));
                Self::try_from((auditor, rule, &ratchet))
            }
            ArchitectureRule::EntityRelationships(inner) => {
                let ratchet = Ratchet::from((
                    auditor,
                    inner.rule_id.as_str(),
                    inner.baseline.as_deref(),
                    inner.retired,
                ));
                Self::try_from((auditor, rule, &ratchet))
            }
            ArchitectureRule::ResourceHygiene(inner) => {
                let ratchet = Ratchet::from((
                    auditor,
                    inner.rule_id.as_str(),
                    inner.baseline.as_deref(),
                    inner.retired,
                ));
                Self::try_from((auditor, rule, &ratchet))
            }
        }
    }
}

impl TryFrom<(&WorkspaceAuditor, &ArchitectureRule, &Ratchet)> for RatchetOutcome {
    type Error = Box<dyn Error + Send + Sync>;

    #[cfg(any(feature = "ci-syntax", test))]
    fn try_from(
        (auditor, rule, ratchet): (&WorkspaceAuditor, &ArchitectureRule, &Ratchet),
    ) -> Result<Self> {
        match rule {
            ArchitectureRule::CrossCrateSystemSets(inner) => {
                let scanner = CrossCrateSystemSetsScanner::try_from((
                    auditor.root.as_path(),
                    &auditor.spec.layers,
                    inner,
                ))?;
                Ok(RatchetOutcome::from((
                    ratchet,
                    auditor.root.as_path(),
                    &BTreeSet::from(&scanner),
                )))
            }
            ArchitectureRule::EntityRelationships(inner) => {
                let scanner = EntityRelationshipsScanner::try_from((
                    auditor.root.as_path(),
                    &auditor.spec.layers,
                    inner,
                ))?;
                Ok(RatchetOutcome::from((
                    ratchet,
                    auditor.root.as_path(),
                    &BTreeSet::from(&scanner),
                )))
            }
            ArchitectureRule::ResourceHygiene(inner) => {
                let scanner = ResourceHygieneScanner::try_from((
                    auditor.root.as_path(),
                    &auditor.spec.layers,
                    inner,
                ))?;
                Ok(RatchetOutcome::from((
                    ratchet,
                    auditor.root.as_path(),
                    &BTreeSet::from(&scanner),
                )))
            }
            _ => Err("Unsupported syntax architecture rule".into()),
        }
    }

    #[cfg(not(any(feature = "ci-syntax", test)))]
    fn try_from(
        (_auditor, rule, _ratchet): (&WorkspaceAuditor, &ArchitectureRule, &Ratchet),
    ) -> Result<Self> {
        let name = match rule {
            ArchitectureRule::CrossCrateSystemSets(_) => "CrossCrateSystemSets",
            ArchitectureRule::EntityRelationships(_) => "EntityRelationships",
            ArchitectureRule::ResourceHygiene(_) => "ResourceHygiene",
            _ => "Syntax",
        };
        Err(format!("Rule `{name}` requires the `ci-syntax` feature on `vmux_dx`").into())
    }
}
