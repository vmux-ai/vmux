use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vmux_path::BoundedFile;

use super::GateStatus;
use super::spec_dag::{DetectedCycles, FlowchartGraph, MermaidBlock};
use super::spec_schema::ResourceAntiPatternAudit;

const MAX_SPEC_BYTES: u64 = 4 * 1024 * 1024;

const REQUIRED_SECTIONS: &[(usize, &str, &[&str])] = &[
    (0, "0. User Impact", &["user impact"]),
    (
        1,
        "1. Crates & Dependencies",
        &["crates & dependencies", "crates and dependencies"],
    ),
    (
        2,
        "2. Plugins & Schedule",
        &["plugins & schedule", "plugins and schedule"],
    ),
    (3, "3. ECS Schema", &["ecs schema"]),
    (4, "4. Contracts", &["contracts"]),
    (
        5,
        "5. Lifecycle & Failures",
        &["lifecycle & failures", "lifecycle and failures"],
    ),
    (6, "6. Phases", &["phases"]),
    (7, "7. Tests & Demo", &["tests & demo", "tests and demo"]),
    (
        8,
        "8. Decisions & Non-Goals",
        &["decisions & non-goals", "decisions and non-goals"],
    ),
];

const USER_IMPACT_JARGON: &[&str] = &[
    "SystemParam",
    "Query<",
    "ResMut",
    "Res<",
    "#[derive",
    "impl Plugin",
    "SystemSet",
    "EntityEvent",
    "MessageReader",
    "MessageWriter",
    "QueryData",
    "QueryFilter",
    "WorkerRuntime, WorkerTaskSpawned, JobWake",
    "AsyncTaskHandle",
    "AsyncIoTask",
    "PostUpdate",
    "PreUpdate",
    "SparseSet",
    "NonSend",
    "#[component]",
    "#[vmux_api",
    "UiState",
    "UiEvent",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecRuleKind {
    MissingSection,
    CrateName,
    DagCycle,
    UserImpactJargon,
    ResourceAntiPattern,
}

impl fmt::Display for SpecRuleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingSection => "missing_section",
            Self::CrateName => "crate_name",
            Self::DagCycle => "dag_cycle",
            Self::UserImpactJargon => "user_impact_jargon",
            Self::ResourceAntiPattern => "resource_anti_pattern",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecViolation {
    pub rule: SpecRuleKind,
    pub line: Option<usize>,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecAuditReport {
    pub ok: bool,
    pub path: String,
    pub sections_found: Vec<String>,
    pub mermaid_graphs_checked: usize,
    pub crate_names_checked: Vec<String>,
    pub violations: Vec<SpecViolation>,
    pub diagnostics: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecAuditError {
    ReadFile { path: PathBuf, detail: String },
}

impl fmt::Display for SpecAuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadFile { path, detail } => {
                write!(f, "Failed to read spec {}: {detail}", path.display())
            }
        }
    }
}

impl Error for SpecAuditError {}

pub(super) struct SpecValidation {
    pub(super) status: GateStatus,
    pub(super) summary: String,
    pub(super) details: Vec<String>,
}

impl From<&Path> for SpecValidation {
    fn from(path: &Path) -> Self {
        match SpecAuditReport::try_from(path) {
            Ok(r) if r.ok => Self {
                status: GateStatus::Passed,
                summary: format!(
                    "spec valid ({} sections, {} mermaid graph(s), {} crate name(s))",
                    r.sections_found.len(),
                    r.mermaid_graphs_checked,
                    r.crate_names_checked.len()
                ),
                details: Vec::new(),
            },
            Ok(r) => Self {
                status: GateStatus::Failed,
                summary: format!("spec check found {} violation(s)", r.violations.len()),
                details: r.diagnostics,
            },
            Err(e) => Self {
                status: GateStatus::Failed,
                summary: e.to_string(),
                details: Vec::new(),
            },
        }
    }
}

struct ParsedSpec {
    sections_found: Vec<String>,
    found_numbers: BTreeSet<usize>,
    has_acceptance_criteria: bool,
    user_impact_lines: Vec<(usize, String)>,
    ecs_schema_lines: Vec<(usize, String)>,
    mermaid_blocks: Vec<MermaidBlock>,
}

impl From<&str> for ParsedSpec {
    fn from(source: &str) -> Self {
        let (mut sections_found, mut found_numbers) = (Vec::new(), BTreeSet::new());
        let (mut has_acceptance_criteria, mut in_glossary) = (false, false);
        let (mut user_impact_lines, mut ecs_schema_lines, mut mermaid_blocks) =
            (Vec::new(), Vec::new(), Vec::new());
        let (mut fence, mut active_mermaid, mut section0_level, mut section3_level) =
            (None, None, None, None);
        for (idx, line) in source.lines().enumerate() {
            let (line_no, trimmed) = (idx + 1, line.trim());
            if let Some(m) = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m)) {
                match fence {
                    None => {
                        fence = Some(m);
                        if trimmed
                            .trim_start_matches(m)
                            .trim()
                            .eq_ignore_ascii_case("mermaid")
                        {
                            active_mermaid = Some(MermaidBlock {
                                index: mermaid_blocks.len() + 1,
                                start_line: line_no,
                                lines: Vec::new(),
                            });
                        }
                    }
                    Some(open) if trimmed.starts_with(open) => {
                        fence = None;
                        if let Some(block) = active_mermaid.take() {
                            mermaid_blocks.push(block);
                        }
                    }
                    Some(_) => {}
                }
                continue;
            }
            if fence.is_some() {
                if let Some(b) = active_mermaid.as_mut() {
                    b.lines.push(line.to_owned());
                }
                continue;
            }
            let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
            if (1..=6).contains(&hashes)
                && let Some(rest) = trimmed.get(hashes..)
                && (rest.starts_with(' ') || rest.starts_with('\t'))
            {
                let title = rest.trim().trim_end_matches('#').trim();
                let lower = title.to_ascii_lowercase();
                if let Some(base) = section0_level {
                    if hashes <= base {
                        section0_level = None;
                        in_glossary = false;
                    } else if lower == "glossary" {
                        in_glossary = true;
                    }
                }
                if let Some(base) = section3_level
                    && hashes <= base
                {
                    section3_level = None;
                }
                if let Some((ns, body)) = lower.split_once('.')
                    && let Ok(num) = ns.trim().parse::<usize>()
                    && REQUIRED_SECTIONS.iter().any(|&(n, _, al)| {
                        n == num && al.iter().any(|a| body.trim().starts_with(a))
                    })
                {
                    found_numbers.insert(num);
                    sections_found.push(title.to_owned());
                    if num == 0 {
                        section0_level = Some(hashes);
                        in_glossary = false;
                    } else if num == 3 {
                        section3_level = Some(hashes);
                    }
                }
                let stripped = lower
                    .split_once('.')
                    .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                    .map_or(lower.as_str(), |(_, r)| r.trim());
                if stripped.starts_with("acceptance criteria") {
                    has_acceptance_criteria = true;
                    sections_found.push(title.to_owned());
                }
            } else if section0_level.is_some() && !in_glossary {
                user_impact_lines.push((line_no, line.to_owned()));
            } else if section3_level.is_some() {
                ecs_schema_lines.push((line_no, line.to_owned()));
            }
        }
        Self {
            sections_found,
            found_numbers,
            has_acceptance_criteria,
            user_impact_lines,
            ecs_schema_lines,
            mermaid_blocks,
        }
    }
}

struct CrateNameAudit(Vec<String>, Vec<SpecViolation>);

impl From<&str> for CrateNameAudit {
    fn from(source: &str) -> Self {
        let mut seen = BTreeMap::<String, usize>::new();
        for (idx, line) in source.lines().enumerate() {
            let (line_no, bytes) = (idx + 1, line.as_bytes());
            let mut pos = 0;
            while pos < bytes.len() {
                let prev_ok = pos == 0
                    || !(bytes[pos - 1].is_ascii_alphanumeric()
                        || matches!(bytes[pos - 1], b'_' | b'-'));
                if prev_ok && line.get(pos..).is_some_and(|r| r.starts_with("vmux_")) {
                    let start = pos;
                    pos += 5;
                    while pos < bytes.len()
                        && (bytes[pos].is_ascii_lowercase()
                            || bytes[pos].is_ascii_digit()
                            || bytes[pos] == b'_')
                    {
                        pos += 1;
                    }
                    if let Some(name) = line.get(start..pos) {
                        seen.entry(name.to_owned()).or_insert(line_no);
                    }
                } else {
                    pos += 1;
                }
            }
            for prefix in ["crates/sdk/", "crates/product/app/", "crates/product/"] {
                let mut cursor = line;
                while let Some((_, after)) = cursor.split_once(prefix) {
                    let tok: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                        .collect();
                    if !tok.is_empty()
                        && !tok.starts_with('<')
                        && !(prefix == "crates/product/" && tok == "app")
                    {
                        seen.entry(tok).or_insert(line_no);
                    }
                    cursor = after;
                }
            }
        }
        let (mut checked, mut violations) = (Vec::with_capacity(seen.len()), Vec::new());
        for (name, line_no) in seen {
            checked.push(name.clone());
            let valid = name.strip_prefix("vmux_").is_some_and(|noun| {
                let mut cs = noun.chars();
                cs.next().is_some_and(|c| c.is_ascii_lowercase())
                    && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            });
            if !valid {
                violations.push(SpecViolation {
                    rule: SpecRuleKind::CrateName,
                    line: Some(line_no),
                    message: format!(
                        "line {line_no}: invalid workspace crate name `{name}` (must use strict 2-word `vmux_<noun>` naming)"
                    ),
                });
            }
        }
        Self(checked, violations)
    }
}

impl From<&str> for SpecAuditReport {
    fn from(source: &str) -> Self {
        let parsed = ParsedSpec::from(source);
        let mut violations = Vec::new();
        for &(number, label, _) in REQUIRED_SECTIONS {
            if !parsed.found_numbers.contains(&number) {
                violations.push(SpecViolation {
                    rule: SpecRuleKind::MissingSection,
                    line: None,
                    message: format!("missing required section `{label}`"),
                });
            }
        }
        if !parsed.has_acceptance_criteria {
            violations.push(SpecViolation {
                rule: SpecRuleKind::MissingSection,
                line: None,
                message: "missing required section `Acceptance Criteria`".into(),
            });
        }
        for (line_no, line) in &parsed.user_impact_lines {
            for &term in USER_IMPACT_JARGON {
                if line.contains(term) {
                    violations.push(SpecViolation {
                        rule: SpecRuleKind::UserImpactJargon,
                        line: Some(*line_no),
                        message: format!(
                            "line {line_no}: Section 0 (User Impact) contains Rust/Bevy jargon `{term}`; use plain user language"
                        ),
                    });
                }
            }
        }
        violations.extend(ResourceAntiPatternAudit::from(parsed.ecs_schema_lines.as_slice()).0);
        let CrateNameAudit(checked, crate_violations) = CrateNameAudit::from(source);
        violations.extend(crate_violations);
        let mut mermaid_graphs_checked = 0usize;
        for block in &parsed.mermaid_blocks {
            if let Some(graph) = Option::<FlowchartGraph>::from(block) {
                mermaid_graphs_checked += 1;
                for cycle in DetectedCycles::from(&graph).0 {
                    violations.push(SpecViolation {
                        rule: SpecRuleKind::DagCycle,
                        line: Some(block.start_line),
                        message: format!(
                            "line {}: Mermaid flowchart #{} contains dependency cycle: {}",
                            block.start_line,
                            block.index,
                            cycle.join(" -> ")
                        ),
                    });
                }
            }
        }
        let diagnostics = violations
            .iter()
            .map(|i| format!("[{}] {}", i.rule, i.message))
            .collect();
        Self {
            ok: violations.is_empty(),
            path: String::new(),
            sections_found: parsed.sections_found,
            mermaid_graphs_checked,
            crate_names_checked: checked,
            violations,
            diagnostics,
        }
    }
}

impl TryFrom<&Path> for SpecAuditReport {
    type Error = SpecAuditError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let source =
            BoundedFile::read_following_symlinks_to_string(path, MAX_SPEC_BYTES).map_err(|e| {
                SpecAuditError::ReadFile {
                    path: path.to_path_buf(),
                    detail: e.to_string(),
                }
            })?;
        let mut report = Self::from(source.as_str());
        report.path = path.display().to_string();
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::{SpecAuditReport, SpecRuleKind};

    fn spec_with_section3(section3: &str) -> String {
        format!(
            "## 0. User Impact\n\
             Plain user outcome.\n\
             \n\
             ## 1. Crates & Dependencies\n\
             `crates/sdk/vmux_net`\n\
             \n\
             ## 2. Plugins & Schedule\n\
             `NetPlugin`\n\
             \n\
             ## 3. ECS Schema\n\
             {section3}\n\
             \n\
             ## 4. Contracts\n\
             Typed messages.\n\
             \n\
             ## 5. Lifecycle & Failures\n\
             Explicit cleanup.\n\
             \n\
             ## 6. Phases\n\
             Phase 1: `vmux_net`.\n\
             \n\
             ## 7. Tests & Demo\n\
             Behavioral tests.\n\
             \n\
             ## 8. Decisions & Non-Goals\n\
             Decided: entity-first.\n\
             \n\
             ## Acceptance Criteria\n\
             - Passes spec audit.\n"
        )
    }

    #[test]
    fn resource_anti_pattern_flags_forbidden_resources_in_section_3() {
        let doc = spec_with_section3(
            "| Entity / Resource | Components / Fields | Ownership / Storage |\n\
             | :--- | :--- | :--- |\n\
             | `DeepLinkRegistry` (`Resource`) | Scheme map | `LinkPlugin` |\n\
             | `SecretBackendConfig` | `Resource` | `SecretPlugin` |\n\
             | Global `Resource` | `SessionStore` | `AuthPlugin` |\n\
             - WorkerPool (Resource)\n\
             - `TaskManager` (`Resource`)\n",
        );
        let report = SpecAuditReport::from(doc.as_str());
        assert!(!report.ok);
        let flagged: Vec<&str> = report
            .violations
            .iter()
            .filter(|v| v.rule == SpecRuleKind::ResourceAntiPattern)
            .map(|v| v.message.as_str())
            .collect();
        for expected in [
            "DeepLinkRegistry",
            "SecretBackendConfig",
            "SessionStore",
            "WorkerPool",
            "TaskManager",
        ] {
            assert!(
                flagged.iter().any(|msg| msg.contains(expected)),
                "expected `{expected}` to be flagged; got {flagged:?}"
            );
        }
        assert_eq!(
            SpecRuleKind::ResourceAntiPattern.to_string(),
            "resource_anti_pattern"
        );
    }

    #[test]
    fn resource_anti_pattern_allows_os_handle_resources_and_entity_components() {
        let doc = spec_with_section3(
            "| Entity / Resource | Components / Fields | Ownership / Storage |\n\
             | :--- | :--- | :--- |\n\
             | `DeepLinkIngress` (OS handle `Resource`) | reads `DeepLinkConfig` component | `LinkPlugin` |\n\
             | Database entity | `DbConnection`, `DbConfig`, `DbPool` | `DbPlugin` |\n\
             | Global `Resource` | Store process clock handle only | `ClockPlugin` |\n\
             - Never declare `*Registry`, `*Manager`, `*Pool`, `*Store`, or `*Config` `Resource`s.\n",
        );
        let report = SpecAuditReport::from(doc.as_str());
        assert!(
            report.ok,
            "expected clean spec, got violations: {:?}",
            report.violations
        );
    }
}
