use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::driver::fs::DxFsIo;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RatchetConfig {
    pub rule_id: String,
    pub baseline_rel_path: Option<String>,
    pub retired: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RatchetViolationKind {
    NewViolation,
    BaselineGrowth,
    RetiredNotEmpty,
    RetiredBaselinePresent,
    InvalidBaseline,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatchetViolation {
    pub rule_id: String,
    pub kind: RatchetViolationKind,
    pub key: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatchetOutcome {
    pub rule_id: String,
    pub current_count: usize,
    pub baseline_count: usize,
    pub violations: Vec<RatchetViolation>,
}

impl RatchetOutcome {
    pub fn is_ok(&self) -> bool {
        self.violations.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BaselineSet {
    entries: BTreeSet<String>,
}

impl FromStr for BaselineSet {
    type Err = String;

    fn from_str(content: &str) -> std::result::Result<Self, Self::Err> {
        let mut entries = BTreeSet::new();
        let mut previous: Option<&str> = None;
        for (index, raw_line) in content.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(prev) = previous
                && line <= prev
            {
                return Err(format!(
                    "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                    index + 1
                ));
            }
            previous = Some(line);
            entries.insert(line.to_string());
        }
        Ok(Self { entries })
    }
}

impl BaselineSet {
    pub fn entries(&self) -> &BTreeSet<String> {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

pub struct Ratchet {
    config: RatchetConfig,
    base_ref: Option<String>,
}

impl Ratchet {
    pub fn new(config: RatchetConfig) -> Self {
        Self {
            config,
            base_ref: None,
        }
    }

    pub fn with_base_ref(mut self, base_ref: impl Into<String>) -> Self {
        self.base_ref = Some(base_ref.into());
        self
    }

    pub fn evaluate(
        &self,
        current: &BTreeSet<String>,
        baseline_head: Option<&BTreeSet<String>>,
        baseline_merge_base: Option<&BTreeSet<String>>,
    ) -> RatchetOutcome {
        let counts: BTreeMap<String, usize> =
            current.iter().map(|key| (key.clone(), 1usize)).collect();
        self.evaluate_counts(&counts, baseline_head, baseline_merge_base)
    }

    pub fn evaluate_counts(
        &self,
        current: &BTreeMap<String, usize>,
        baseline_head: Option<&BTreeSet<String>>,
        baseline_merge_base: Option<&BTreeSet<String>>,
    ) -> RatchetOutcome {
        let evaluator = RatchetEvaluator {
            rule_id: &self.config.rule_id,
            retired: self.config.retired,
        };
        evaluator.run(current, baseline_head, baseline_merge_base)
    }

    pub fn evaluate_workspace<F>(&self, root: &Path, scan: F) -> RatchetOutcome
    where
        F: FnOnce(&Path) -> BTreeSet<String>,
    {
        self.evaluate_workspace_counts(root, |workspace_root| {
            scan(workspace_root)
                .into_iter()
                .map(|key| (key, 1usize))
                .collect()
        })
    }

    pub fn evaluate_workspace_counts<F>(&self, root: &Path, scan: F) -> RatchetOutcome
    where
        F: FnOnce(&Path) -> BTreeMap<String, usize>,
    {
        let current = scan(root);
        let loader = BaselineLoader {
            root,
            rule_id: &self.config.rule_id,
            retired: self.config.retired,
            base_ref: self.base_ref.as_deref(),
        };
        let (head, base, mut load_violations) = match &self.config.baseline_rel_path {
            Some(rel_path) => loader.load(rel_path),
            None => (None, None, Vec::new()),
        };
        let mut outcome = self.evaluate_counts(
            &current,
            head.as_ref().map(BaselineSet::entries),
            base.as_ref().map(BaselineSet::entries),
        );
        load_violations.extend(outcome.violations);
        outcome.violations = load_violations;
        outcome
    }
}

struct RatchetEvaluator<'a> {
    rule_id: &'a str,
    retired: bool,
}

impl RatchetEvaluator<'_> {
    fn run(
        &self,
        current: &BTreeMap<String, usize>,
        baseline_head: Option<&BTreeSet<String>>,
        baseline_merge_base: Option<&BTreeSet<String>>,
    ) -> RatchetOutcome {
        let mut violations = Vec::new();
        let current_count: usize = current.values().sum();
        let baseline_count = baseline_head.map_or(0, BTreeSet::len);
        if self.retired {
            for (key, &count) in current {
                if count > 0 {
                    violations.push(self.violation(
                        RatchetViolationKind::RetiredNotEmpty,
                        key,
                        format!("rule is retired (zero debt) but found {count} violation(s)"),
                    ));
                }
            }
            if let Some(head) = baseline_head {
                for key in head {
                    violations.push(self.violation(
                        RatchetViolationKind::RetiredBaselinePresent,
                        key,
                        "rule is retired; remove remaining baseline entries".to_string(),
                    ));
                }
            }
        } else {
            for (key, &count) in current {
                let allowed = usize::from(baseline_head.is_some_and(|set| set.contains(key)));
                if count > allowed {
                    violations.push(self.violation(
                        RatchetViolationKind::NewViolation,
                        key,
                        format!("found {count}, baseline allows {allowed}"),
                    ));
                }
            }
        }
        if let (Some(head), Some(base)) = (baseline_head, baseline_merge_base) {
            for added in head.difference(base) {
                violations.push(self.violation(
                    RatchetViolationKind::BaselineGrowth,
                    added,
                    "baseline is shrink-only and may not add new entries".to_string(),
                ));
            }
        }
        RatchetOutcome {
            rule_id: self.rule_id.to_string(),
            current_count,
            baseline_count,
            violations,
        }
    }

    fn violation(&self, kind: RatchetViolationKind, key: &str, detail: String) -> RatchetViolation {
        RatchetViolation {
            rule_id: self.rule_id.to_string(),
            kind,
            key: key.to_string(),
            detail,
        }
    }
}

struct BaselineLoader<'a> {
    root: &'a Path,
    rule_id: &'a str,
    retired: bool,
    base_ref: Option<&'a str>,
}

impl BaselineLoader<'_> {
    fn load(
        &self,
        rel_path: &str,
    ) -> (
        Option<BaselineSet>,
        Option<BaselineSet>,
        Vec<RatchetViolation>,
    ) {
        let mut violations = Vec::new();
        let full_path = self.root.join(rel_path);
        let head = if DxFsIo::is_regular_non_symlink_file(&full_path) {
            match DxFsIo::read_to_string(&full_path) {
                Ok(content) => match BaselineSet::from_str(&content) {
                    Ok(set) => Some(set),
                    Err(error) => {
                        violations.push(RatchetViolation {
                            rule_id: self.rule_id.to_string(),
                            kind: RatchetViolationKind::InvalidBaseline,
                            key: rel_path.to_string(),
                            detail: error,
                        });
                        None
                    }
                },
                Err(error) => {
                    violations.push(RatchetViolation {
                        rule_id: self.rule_id.to_string(),
                        kind: RatchetViolationKind::InvalidBaseline,
                        key: rel_path.to_string(),
                        detail: error.to_string(),
                    });
                    None
                }
            }
        } else if !self.retired {
            violations.push(RatchetViolation {
                rule_id: self.rule_id.to_string(),
                kind: RatchetViolationKind::InvalidBaseline,
                key: rel_path.to_string(),
                detail: "declared baseline file does not exist".to_string(),
            });
            None
        } else {
            None
        };
        let base = DxFsIo::git_show_base_file(self.root, self.base_ref, rel_path)
            .and_then(|content| BaselineSet::from_str(&content).ok());
        (head, base, violations)
    }
}
