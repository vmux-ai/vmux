use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::environment::{CommandSpec, Environment};
use std::process::Command;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckGate;

#[derive(
    Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum GateKind {
    Fmt,
    Test,
    Clippy,
    EcsLint,
    Conventions,
    Policy,
    I18n,
    Demo,
    Spec,
}

impl fmt::Display for GateKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Fmt => "fmt",
            Self::Test => "test",
            Self::Clippy => "clippy",
            Self::EcsLint => "ecs-lint",
            Self::Conventions => "conventions",
            Self::Policy => "policy",
            Self::I18n => "i18n",
            Self::Demo => "demo",
            Self::Spec => "spec",
        };
        formatter.write_str(label)
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateStatus {
    #[default]
    Pending,
    Passed,
    Failed,
    Skipped,
}

impl fmt::Display for GateStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Pending => "PENDING",
            Self::Passed => "PASS",
            Self::Failed => "FAIL",
            Self::Skipped => "SKIP",
        };
        formatter.write_str(label)
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateDiagnostics {
    pub summary: String,
    pub duration_ms: u64,
    pub details: Vec<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckWorkspace {
    pub root: PathBuf,
    pub scope_all: bool,
    pub json: bool,
    pub base_ref: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckI18n {
    pub root: PathBuf,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckDemo {
    pub root: PathBuf,
    pub json: bool,
    pub spec: Option<PathBuf>,
    pub demos_ron: Option<PathBuf>,
    pub only: Option<String>,
    pub check_stale: bool,
    pub warn_only: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckSpec {
    pub path: PathBuf,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckFormat {
    pub json: bool,
    pub mode: &'static str,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckScope {
    pub full_workspace: bool,
    pub base_ref: String,
    pub changed_files: Vec<String>,
    pub test_packages: Vec<String>,
    pub lint_packages: Vec<String>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckPlanned;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckExecuted;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckReportOutput(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateJsonReport {
    pub gate: GateKind,
    pub status: GateStatus,
    pub duration_ms: u64,
    pub summary: String,
    pub details: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckJsonReport {
    pub ok: bool,
    pub mode: String,
    pub scope: CheckScope,
    pub total_duration_ms: u64,
    pub gates: Vec<GateJsonReport>,
}

pub(super) struct RenderedReport(pub(super) String);

impl From<&CheckJsonReport> for RenderedReport {
    fn from(report: &CheckJsonReport) -> Self {
        let mut lines = Vec::new();
        if report.mode == "workspace" {
            if report.scope.full_workspace {
                lines.push("vmux check: full workspace scope".into());
            } else if report.scope.lint_packages.is_empty() {
                lines.push(format!(
                    "vmux check: 0 changed Rust crates against {}",
                    report.scope.base_ref
                ));
            } else {
                lines.push(format!(
                    "vmux check: {} changed crate(s) against {} ({})",
                    report.scope.lint_packages.len(),
                    report.scope.base_ref,
                    report.scope.lint_packages.join(", ")
                ));
            }
        }
        for entry in &report.gates {
            lines.push(format!(
                "  [{:<4}] {:<12} {:>6}ms  {}",
                entry.status.to_string(),
                entry.gate.to_string(),
                entry.duration_ms,
                entry.summary
            ));
            for detail in &entry.details {
                lines.push(format!("         {detail}"));
            }
        }
        let verdict = if report.ok { "PASS" } else { "FAIL" };
        lines.push(format!(
            "Result: {verdict} ({}ms)",
            report.total_duration_ms
        ));
        Self(lines.join("\n"))
    }
}

pub(super) struct ChangedFiles {
    pub(super) merge_base: Option<String>,
    pub(super) files: Vec<PathBuf>,
}

impl TryFrom<(&Path, &str)> for ChangedFiles {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, base_ref): (&Path, &str)) -> Result<Self> {
        let env = Environment::default();
        let merge_base = {
            let mut command = Command::from(CommandSpec(&env, "git", root));
            command.args(["merge-base", "--", base_ref, "HEAD"]);
            let output = command.output()?;
            if output.status.success() {
                let sha = String::from_utf8(output.stdout)?.trim().to_owned();
                if sha.is_empty() { None } else { Some(sha) }
            } else {
                None
            }
        };
        let mut files = BTreeSet::new();
        if let Some(base) = &merge_base {
            let mut diff = Command::from(CommandSpec(&env, "git", root));
            diff.args(["diff", "--name-only", "--no-renames", "-z", base, "--"]);
            let output = diff.output()?;
            if output.status.success() {
                let text = String::from_utf8(output.stdout)?;
                for entry in text.split('\0') {
                    if !entry.is_empty() {
                        files.insert(PathBuf::from(entry));
                    }
                }
            }
        }
        let mut untracked = Command::from(CommandSpec(&env, "git", root));
        untracked.args(["ls-files", "--others", "--exclude-standard", "-z"]);
        let output = untracked.output()?;
        if output.status.success() {
            let text = String::from_utf8(output.stdout)?;
            for entry in text.split('\0') {
                if !entry.is_empty() {
                    files.insert(PathBuf::from(entry));
                }
            }
        }
        Ok(Self {
            merge_base,
            files: files.into_iter().collect(),
        })
    }
}
