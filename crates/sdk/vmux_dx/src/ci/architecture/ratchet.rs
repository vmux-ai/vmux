use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Stdio;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use vmux_job::process::GitEnv;
use vmux_path::BoundedFile;

use crate::environment::Environment;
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

    fn from_str(content: &str) -> Result<Self, Self::Err> {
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

    fn from_str(content: &str) -> Result<Self, Self::Err> {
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
}

pub struct Ratchet {
    config: RatchetConfig,
    base_ref: Option<String>,
}

impl From<(RatchetConfig, Option<&str>)> for Ratchet {
    fn from((config, base_ref): (RatchetConfig, Option<&str>)) -> Self {
        Self {
            config,
            base_ref: base_ref.map(str::to_owned),
        }
    }
}

impl Ratchet {
    pub fn new(config: RatchetConfig) -> Self {
        Self {
            config,
            base_ref: None,
        }
    }

    pub fn evaluate(
        &self,
        current: &BTreeSet<String>,
        baseline_head: Option<&BTreeSet<String>>,
        baseline_merge_base: Option<&BTreeSet<String>>,
    ) -> RatchetOutcome {
        let counts: BTreeMap<String, usize> =
            current.iter().map(|key| (key.clone(), 1usize)).collect();
        let head: Option<BTreeMap<String, usize>> =
            baseline_head.map(|set| set.iter().map(|key| (key.clone(), 1usize)).collect());
        let base: Option<BTreeMap<String, usize>> =
            baseline_merge_base.map(|set| set.iter().map(|key| (key.clone(), 1usize)).collect());
        self.evaluate_counted_map(&counts, head.as_ref(), base.as_ref())
    }

    pub fn evaluate_counted_map(
        &self,
        current: &BTreeMap<String, usize>,
        baseline_head: Option<&BTreeMap<String, usize>>,
        baseline_merge_base: Option<&BTreeMap<String, usize>>,
    ) -> RatchetOutcome {
        RatchetOutcome::from((
            self.config.rule_id.as_str(),
            self.config.retired,
            current,
            baseline_head,
            baseline_merge_base,
        ))
    }

    pub fn evaluate_workspace<F>(&self, root: &Path, scan: F) -> RatchetOutcome
    where
        F: FnOnce(&Path) -> BTreeSet<String>,
    {
        let counts: BTreeMap<String, usize> =
            scan(root).into_iter().map(|key| (key, 1usize)).collect();
        SetWorkspaceOutcome::from((self, root, &counts)).0
    }
}

impl
    From<(
        &str,
        bool,
        &BTreeMap<String, usize>,
        Option<&BTreeMap<String, usize>>,
        Option<&BTreeMap<String, usize>>,
    )> for RatchetOutcome
{
    fn from(
        (rule_id, retired, current, baseline_head, baseline_merge_base): (
            &str,
            bool,
            &BTreeMap<String, usize>,
            Option<&BTreeMap<String, usize>>,
            Option<&BTreeMap<String, usize>>,
        ),
    ) -> Self {
        let mut violations = Vec::new();
        let current_count: usize = current.values().sum();
        let baseline_count: usize = baseline_head.map_or(0, |map| map.values().sum());
        let mut push = |kind, key: &str, detail: String| {
            violations.push(RatchetViolation {
                rule_id: rule_id.to_string(),
                kind,
                key: key.to_string(),
                detail,
            });
        };
        if retired {
            for (key, &count) in current {
                if count > 0 {
                    push(
                        RatchetViolationKind::RetiredNotEmpty,
                        key,
                        format!("rule is retired (zero debt) but found {count} violation(s)"),
                    );
                }
            }
            if let Some(head) = baseline_head {
                for key in head.keys() {
                    push(
                        RatchetViolationKind::RetiredBaselinePresent,
                        key,
                        "rule is retired; remove remaining baseline entries".to_string(),
                    );
                }
            }
        } else {
            for (key, &count) in current {
                let allowed = baseline_head
                    .and_then(|map| map.get(key).copied())
                    .unwrap_or(0);
                if count > allowed {
                    push(
                        RatchetViolationKind::NewViolation,
                        key,
                        format!("found {count}, baseline allows {allowed}"),
                    );
                }
            }
        }
        if let (Some(head), Some(base)) = (baseline_head, baseline_merge_base) {
            for (key, &head_count) in head {
                match base.get(key).copied() {
                    None => push(
                        RatchetViolationKind::BaselineGrowth,
                        key,
                        "baseline is shrink-only and may not add new entries".to_string(),
                    ),
                    Some(base_count) if head_count > base_count => push(
                        RatchetViolationKind::BaselineGrowth,
                        key,
                        format!(
                            "baseline is shrink-only and may not increase count from {base_count} to {head_count}"
                        ),
                    ),
                    Some(_) => {}
                }
            }
        }
        Self {
            rule_id: rule_id.to_string(),
            current_count,
            baseline_count,
            violations,
        }
    }
}

pub(super) struct SetWorkspaceOutcome(pub(super) RatchetOutcome);

impl From<(&Ratchet, &Path, &BTreeMap<String, usize>)> for SetWorkspaceOutcome {
    fn from((ratchet, root, current): (&Ratchet, &Path, &BTreeMap<String, usize>)) -> Self {
        let LoadedBaselines(head, base, mut load_violations) =
            match ratchet.config.baseline_rel_path.as_deref() {
                Some(path) => LoadedBaselines::<BaselineSet>::from((
                    root,
                    ratchet.config.rule_id.as_str(),
                    ratchet.config.retired,
                    ratchet.base_ref.as_deref(),
                    path,
                )),
                None => LoadedBaselines(None, None, Vec::new()),
            };
        let head_map: Option<BTreeMap<String, usize>> = head.as_ref().map(|set| {
            set.entries()
                .iter()
                .map(|key| (key.clone(), 1usize))
                .collect()
        });
        let base_map: Option<BTreeMap<String, usize>> = base.as_ref().map(|set| {
            set.entries()
                .iter()
                .map(|key| (key.clone(), 1usize))
                .collect()
        });
        let mut outcome = RatchetOutcome::from((
            ratchet.config.rule_id.as_str(),
            ratchet.config.retired,
            current,
            head_map.as_ref(),
            base_map.as_ref(),
        ));
        load_violations.extend(outcome.violations);
        outcome.violations = load_violations;
        Self(outcome)
    }
}

pub(super) struct CountedWorkspaceOutcome(pub(super) RatchetOutcome);

impl From<(&Ratchet, &Path, &BTreeMap<String, usize>)> for CountedWorkspaceOutcome {
    fn from((ratchet, root, current): (&Ratchet, &Path, &BTreeMap<String, usize>)) -> Self {
        let LoadedBaselines(head, base, mut load_violations) =
            match ratchet.config.baseline_rel_path.as_deref() {
                Some(path) => LoadedBaselines::<BaselineCounts>::from((
                    root,
                    ratchet.config.rule_id.as_str(),
                    ratchet.config.retired,
                    ratchet.base_ref.as_deref(),
                    path,
                )),
                None => LoadedBaselines(None, None, Vec::new()),
            };
        let mut outcome = RatchetOutcome::from((
            ratchet.config.rule_id.as_str(),
            ratchet.config.retired,
            current,
            head.as_ref().map(BaselineCounts::entries),
            base.as_ref().map(BaselineCounts::entries),
        ));
        load_violations.extend(outcome.violations);
        outcome.violations = load_violations;
        Self(outcome)
    }
}

struct LoadedBaselines<T>(Option<T>, Option<T>, Vec<RatchetViolation>);

impl<T: FromStr<Err = String>> From<(&Path, &str, bool, Option<&str>, &str)>
    for LoadedBaselines<T>
{
    fn from(
        (root, rule_id, retired, base_ref, rel_path): (&Path, &str, bool, Option<&str>, &str),
    ) -> Self {
        let mut violations = Vec::new();
        let invalid = |detail: String| RatchetViolation {
            rule_id: rule_id.to_string(),
            kind: RatchetViolationKind::InvalidBaseline,
            key: rel_path.to_string(),
            detail,
        };
        let full_path = root.join(rel_path);
        let head = if ReadSymlinkMetadata::try_from(full_path.clone())
            .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink())
        {
            match BoundedFile::read_regular_to_string(&full_path, 16 * 1024 * 1024) {
                Ok(content) => match T::from_str(&content) {
                    Ok(set) => Some(set),
                    Err(error) => {
                        violations.push(invalid(error));
                        None
                    }
                },
                Err(error) => {
                    violations.push(invalid(error.to_string()));
                    None
                }
            }
        } else if !retired {
            violations.push(invalid("declared baseline file does not exist".into()));
            None
        } else {
            None
        };
        let base = BaseFileContent::from((root, base_ref, rel_path))
            .0
            .and_then(|content| T::from_str(&content).ok());
        Self(head, base, violations)
    }
}

struct BaseFileContent(Option<String>);

impl From<(&Path, Option<&str>, &str)> for BaseFileContent {
    fn from((root, base_ref, rel_path): (&Path, Option<&str>, &str)) -> Self {
        let candidates: Vec<&str> = match base_ref {
            Some(reference) => vec![reference],
            None => vec!["origin/main", "main"],
        };
        let mut resolved = None;
        let env = Environment::current();
        for candidate in &candidates {
            let mut command = env.command("git", root);
            GitEnv::scrub(&mut command);
            let output = command
                .args(["merge-base", candidate, "HEAD"])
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
        let Some(target_ref) =
            resolved.or_else(|| candidates.first().map(|item| (*item).to_string()))
        else {
            return Self(None);
        };
        let mut command = env.command("git", root);
        GitEnv::scrub(&mut command);
        let Ok(output) = command
            .args(["show", &format!("{target_ref}:{rel_path}")])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Self(None);
        };
        if output.status.success() {
            return Self(String::from_utf8(output.stdout).ok());
        }
        Self(None)
    }
}
