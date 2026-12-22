use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use vmux_job::Job;
use vmux_job::blocking::Lane;
use vmux_path::BoundedFile;

use crate::fs_jobs::ReadSymlinkMetadata;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BaselineCounts {
    entries: BTreeMap<String, usize>,
}

impl FromStr for BaselineCounts {
    type Err = String;

    fn from_str(content: &str) -> std::result::Result<Self, Self::Err> {
        let mut entries = BTreeMap::new();
        let mut previous: Option<String> = None;
        for (index, raw_line) in content.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let (key, count) = match line.rsplit_once('|') {
                Some((path, count_str)) => {
                    if path.is_empty() || path.contains('|') {
                        return Err(format!(
                            "line {}: invalid counted baseline entry `{line}` (expected `<key>|<count>`)",
                            index + 1
                        ));
                    }
                    let parsed: usize = count_str.parse().map_err(|_| {
                        format!(
                            "line {}: invalid count `{count_str}` in `{line}`",
                            index + 1
                        )
                    })?;
                    if parsed == 0 {
                        return Err(format!(
                            "line {}: baseline count must be > 0 for `{path}`",
                            index + 1
                        ));
                    }
                    (path, parsed)
                }
                None => (line, 1usize),
            };
            if let Some(prev) = &previous
                && key <= prev.as_str()
            {
                return Err(format!(
                    "line {}: baseline must be strictly sorted and deduplicated (`{key}` after `{prev}`)",
                    index + 1
                ));
            }
            previous = Some(key.to_string());
            entries.insert(key.to_string(), count);
        }
        Ok(Self { entries })
    }
}

impl BaselineCounts {
    pub fn entries(&self) -> &BTreeMap<String, usize> {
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
        let head = baseline_head.map(RatchetEvaluator::set_to_counts);
        let base = baseline_merge_base.map(RatchetEvaluator::set_to_counts);
        self.evaluate_counted_map(current, head.as_ref(), base.as_ref())
    }

    pub fn evaluate_counted_map(
        &self,
        current: &BTreeMap<String, usize>,
        baseline_head: Option<&BTreeMap<String, usize>>,
        baseline_merge_base: Option<&BTreeMap<String, usize>>,
    ) -> RatchetOutcome {
        RatchetEvaluator {
            rule_id: &self.config.rule_id,
            retired: self.config.retired,
        }
        .run(current, baseline_head, baseline_merge_base)
    }

    pub fn evaluate_workspace<F>(&self, root: &Path, scan: F) -> RatchetOutcome
    where
        F: FnOnce(&Path) -> BTreeSet<String>,
    {
        self.evaluate_workspace_counts(root, |workspace_root| {
            RatchetEvaluator::set_to_counts(&scan(workspace_root))
        })
    }

    pub fn evaluate_workspace_counts<F>(&self, root: &Path, scan: F) -> RatchetOutcome
    where
        F: FnOnce(&Path) -> BTreeMap<String, usize>,
    {
        self.loader(root)
            .evaluate_set_workspace(&scan(root), self.config.baseline_rel_path.as_deref())
    }

    pub fn evaluate_counted_workspace<F>(&self, root: &Path, scan: F) -> RatchetOutcome
    where
        F: FnOnce(&Path) -> BTreeMap<String, usize>,
    {
        self.loader(root)
            .evaluate_counted_workspace(&scan(root), self.config.baseline_rel_path.as_deref())
    }

    fn loader<'a>(&'a self, root: &'a Path) -> BaselineLoader<'a> {
        BaselineLoader {
            root,
            rule_id: &self.config.rule_id,
            retired: self.config.retired,
            base_ref: self.base_ref.as_deref(),
        }
    }
}

struct RatchetEvaluator<'a> {
    rule_id: &'a str,
    retired: bool,
}

impl RatchetEvaluator<'_> {
    fn set_to_counts(set: &BTreeSet<String>) -> BTreeMap<String, usize> {
        set.iter().map(|key| (key.clone(), 1usize)).collect()
    }
    fn run(
        &self,
        current: &BTreeMap<String, usize>,
        baseline_head: Option<&BTreeMap<String, usize>>,
        baseline_merge_base: Option<&BTreeMap<String, usize>>,
    ) -> RatchetOutcome {
        let mut violations = Vec::new();
        let current_count: usize = current.values().sum();
        let baseline_count: usize = baseline_head.map_or(0, |map| map.values().sum());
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
                for key in head.keys() {
                    violations.push(self.violation(
                        RatchetViolationKind::RetiredBaselinePresent,
                        key,
                        "rule is retired; remove remaining baseline entries".to_string(),
                    ));
                }
            }
        } else {
            for (key, &count) in current {
                let allowed = baseline_head
                    .and_then(|map| map.get(key).copied())
                    .unwrap_or(0);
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
            for (key, &head_count) in head {
                match base.get(key).copied() {
                    None => violations.push(self.violation(
                        RatchetViolationKind::BaselineGrowth,
                        key,
                        "baseline is shrink-only and may not add new entries".to_string(),
                    )),
                    Some(base_count) if head_count > base_count => violations.push(self.violation(
                        RatchetViolationKind::BaselineGrowth,
                        key,
                        format!(
                            "baseline is shrink-only and may not increase count from {base_count} to {head_count}"
                        ),
                    )),
                    Some(_) => {}
                }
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
    fn evaluate_set_workspace(
        &self,
        current: &BTreeMap<String, usize>,
        rel_path: Option<&str>,
    ) -> RatchetOutcome {
        let (head, base, mut load_violations) = match rel_path {
            Some(path) => self.load_parsed::<BaselineSet>(path),
            None => (None, None, Vec::new()),
        };
        let head_map = head
            .as_ref()
            .map(|set| RatchetEvaluator::set_to_counts(set.entries()));
        let base_map = base
            .as_ref()
            .map(|set| RatchetEvaluator::set_to_counts(set.entries()));
        let mut outcome = RatchetEvaluator {
            rule_id: self.rule_id,
            retired: self.retired,
        }
        .run(current, head_map.as_ref(), base_map.as_ref());
        load_violations.extend(outcome.violations);
        outcome.violations = load_violations;
        outcome
    }

    fn evaluate_counted_workspace(
        &self,
        current: &BTreeMap<String, usize>,
        rel_path: Option<&str>,
    ) -> RatchetOutcome {
        let (head, base, mut load_violations) = match rel_path {
            Some(path) => self.load_parsed::<BaselineCounts>(path),
            None => (None, None, Vec::new()),
        };
        let mut outcome = RatchetEvaluator {
            rule_id: self.rule_id,
            retired: self.retired,
        }
        .run(
            current,
            head.as_ref().map(BaselineCounts::entries),
            base.as_ref().map(BaselineCounts::entries),
        );
        load_violations.extend(outcome.violations);
        outcome.violations = load_violations;
        outcome
    }

    fn load_parsed<T: FromStr<Err = String>>(
        &self,
        rel_path: &str,
    ) -> (Option<T>, Option<T>, Vec<RatchetViolation>) {
        let mut violations = Vec::new();
        let full_path = self.root.join(rel_path);
        let head = if ReadSymlinkMetadata(full_path.clone())
            .run()
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
        {
            match BoundedFile::read_regular_to_string(&full_path, 16 * 1024 * 1024) {
                Ok(content) => match T::from_str(&content) {
                    Ok(set) => Some(set),
                    Err(error) => {
                        violations.push(self.invalid(rel_path, error));
                        None
                    }
                },
                Err(error) => {
                    violations.push(self.invalid(rel_path, error.to_string()));
                    None
                }
            }
        } else if !self.retired {
            violations.push(self.invalid(rel_path, "declared baseline file does not exist".into()));
            None
        } else {
            None
        };
        let base = ShowBaseFileJob {
            root: self.root.to_path_buf(),
            base_ref: self.base_ref.map(str::to_owned),
            rel_path: rel_path.to_owned(),
        }
        .run()
        .and_then(|content| T::from_str(&content).ok());
        (head, base, violations)
    }

    fn invalid(&self, rel_path: &str, detail: String) -> RatchetViolation {
        RatchetViolation {
            rule_id: self.rule_id.to_string(),
            kind: RatchetViolationKind::InvalidBaseline,
            key: rel_path.to_string(),
            detail,
        }
    }
}

#[derive(Clone)]
struct ShowBaseFileJob {
    root: PathBuf,
    base_ref: Option<String>,
    rel_path: String,
}

impl Job for ShowBaseFileJob {
    type Output = Option<String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let candidates: Vec<&str> = match self.base_ref.as_deref() {
            Some(reference) => vec![reference],
            None => vec!["origin/main", "main"],
        };
        let mut resolved = None;
        for candidate in &candidates {
            let mut command = Command::new("git");
            vmux_job::process::GitEnv::scrub(&mut command);
            let output = command
                .args(["merge-base", candidate, "HEAD"])
                .current_dir(&self.root)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok();
            if let Some(out) = output.filter(|item| item.status.success())
                && let Ok(text) = String::from_utf8(out.stdout)
            {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    resolved = Some(trimmed.to_string());
                    break;
                }
            }
        }
        let target_ref = resolved.or_else(|| candidates.first().map(|item| (*item).to_string()))?;
        let mut command = Command::new("git");
        vmux_job::process::GitEnv::scrub(&mut command);
        let output = command
            .args(["show", &format!("{target_ref}:{}", self.rel_path)])
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if output.status.success() {
            return String::from_utf8(output.stdout).ok();
        }
        None
    }
}
