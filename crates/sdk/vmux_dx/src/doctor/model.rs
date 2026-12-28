use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoctorCheck;

#[derive(
    Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum DoctorCheckKind {
    RustToolchain,
    NightlyDylint,
    BrowserRuntime,
    GitHooks,
    DiskHeadroom,
}

impl From<DoctorCheckKind> for &'static str {
    fn from(kind: DoctorCheckKind) -> Self {
        match kind {
            DoctorCheckKind::RustToolchain => "rust_toolchain",
            DoctorCheckKind::NightlyDylint => "nightly_dylint",
            DoctorCheckKind::BrowserRuntime => "browser_runtime",
            DoctorCheckKind::GitHooks => "git_hooks",
            DoctorCheckKind::DiskHeadroom => "disk_headroom",
        }
    }
}

#[derive(
    Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum DoctorCheckStatus {
    Pass,
    Warn,
    Fail,
}

impl From<DoctorCheckStatus> for &'static str {
    fn from(status: DoctorCheckStatus) -> Self {
        match status {
            DoctorCheckStatus::Pass => "PASS",
            DoctorCheckStatus::Warn => "WARN",
            DoctorCheckStatus::Fail => "FAIL",
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorCheckDetail {
    pub summary: String,
    pub remediation: Option<String>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoctorFormat {
    #[default]
    Text,
    Json,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserRuntimeState {
    #[default]
    Unavailable,
    FallbackOnly,
    Ready,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserRuntimeProbe {
    pub platform: String,
    pub kind: String,
    pub state: BrowserRuntimeState,
    pub detail: String,
    pub remediation: Option<String>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorProbeSnapshot {
    pub rustc_version: Option<String>,
    pub cargo_version: Option<String>,
    pub nightly_toolchain: Option<String>,
    pub cargo_dylint_version: Option<String>,
    pub browser_runtime: BrowserRuntimeProbe,
    pub git_repo_detected: bool,
    pub git_pre_push_hook: bool,
    pub disk_available_bytes: Option<u64>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DoctorSpec {
    pub root: PathBuf,
    pub format: DoctorFormat,
    pub disk_warn_gib: u64,
    pub disk_fail_gib: u64,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StandaloneDoctor;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DoctorParsed;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DoctorEvaluated;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorCheckEntry {
    pub kind: DoctorCheckKind,
    pub status: DoctorCheckStatus,
    pub summary: String,
    pub remediation: Option<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub pass_count: usize,
    pub warn_count: usize,
    pub fail_count: usize,
    pub checks: Vec<DoctorCheckEntry>,
}

impl From<&DoctorReport> for String {
    fn from(report: &DoctorReport) -> Self {
        let mut lines = Vec::with_capacity(report.checks.len() * 2 + 2);
        let headline = if report.ok {
            "vmux doctor: environment healthy"
        } else {
            "vmux doctor: environment issues detected"
        };
        lines.push(headline.to_owned());
        for entry in &report.checks {
            let status: &'static str = entry.status.into();
            let kind: &'static str = entry.kind.into();
            lines.push(format!("  [{status}] {kind}: {}", entry.summary));
            if let Some(remediation) = &entry.remediation {
                lines.push(format!("         fix: {remediation}"));
            }
        }
        lines.push(format!(
            "Summary: {} passed, {} warnings, {} failed",
            report.pass_count, report.warn_count, report.fail_count
        ));
        lines.join("\n")
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DoctorReportOutput(pub String);
