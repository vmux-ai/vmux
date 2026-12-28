use std::env;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::Order;
use vmux_ecs::cli::{CliArgOsValue, CliFlag, CliInvocation, CliOutcome};

use crate::environment::ProcessEnvironment;
use crate::intake::{PrepareSet, ToolsPrepared};
use crate::repository::Checkout;

mod evaluate;
mod probe;
#[cfg(test)]
mod tests;

pub const DEFAULT_DISK_WARN_GIB: u64 = 20;
pub const DEFAULT_DISK_FAIL_GIB: u64 = 5;

pub struct DoctorPlugin;

impl Plugin for DoctorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProcessEnvironment>()
            .add_plugins((probe::ProbePlugin, evaluate::EvaluatePlugin))
            .configure_sets(
                Update,
                (
                    DoctorSet::Parse,
                    DoctorSet::Probe,
                    DoctorSet::Evaluate,
                    DoctorSet::Report,
                )
                    .chain()
                    .in_set(PrepareSet::Onboard),
            )
            .add_systems(Update, parse.in_set(DoctorSet::Parse))
            .add_systems(Update, report.in_set(DoctorSet::Report));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum DoctorSet {
    Parse,
    Probe,
    Evaluate,
    Report,
}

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

fn parse(
    requests: Query<
        (Entity, &CliInvocation, Option<&Checkout>),
        (
            Or<(
                With<ToolsPrepared>,
                With<StandaloneDoctor>,
                With<DoctorProbeSnapshot>,
            )>,
            Without<DoctorParsed>,
            Without<DoctorSpec>,
            Without<CliOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, invocation, checkout) in &requests {
        if invocation.command != "dx.doctor" {
            continue;
        }
        let root = match checkout.map(|item| item.root.clone()) {
            Some(path) => path,
            None => match CliArgOsValue::from((invocation, "root"))
                .0
                .map(PathBuf::from)
                .map_or_else(env::current_dir, Ok)
            {
                Ok(path) => path,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((DoctorParsed, CliOutcome(Err(error.to_string()))));
                    continue;
                }
            },
        };
        let format = if CliFlag::from((invocation, "json")).0 {
            DoctorFormat::Json
        } else {
            DoctorFormat::Text
        };
        commands.entity(entity).insert((
            DoctorParsed,
            DoctorSpec {
                root,
                format,
                disk_warn_gib: DEFAULT_DISK_WARN_GIB,
                disk_fail_gib: DEFAULT_DISK_FAIL_GIB,
            },
        ));
    }
}

fn report(
    requests: Query<
        (Entity, &DoctorSpec),
        (
            With<DoctorEvaluated>,
            Without<DoctorReport>,
            Without<CliOutcome>,
        ),
    >,
    checks: Query<
        (
            &ChildOf,
            &Order,
            &DoctorCheckKind,
            &DoctorCheckStatus,
            &DoctorCheckDetail,
        ),
        With<DoctorCheck>,
    >,
    mut commands: Commands,
) {
    for (entity, spec) in &requests {
        let mut owned: Vec<_> = checks
            .iter()
            .filter(|(parent, _, _, _, _)| parent.parent() == entity)
            .collect();
        owned.sort_by_key(|(_, order, _, _, _)| order.0);

        let (mut pass_count, mut warn_count, mut fail_count) = (0usize, 0usize, 0usize);
        let mut entries = Vec::with_capacity(owned.len());
        for (_, _, kind, status, detail) in owned {
            match status {
                DoctorCheckStatus::Pass => pass_count += 1,
                DoctorCheckStatus::Warn => warn_count += 1,
                DoctorCheckStatus::Fail => fail_count += 1,
            }
            entries.push(DoctorCheckEntry {
                kind: *kind,
                status: *status,
                summary: detail.summary.clone(),
                remediation: detail.remediation.clone(),
            });
        }
        let payload = DoctorReport {
            ok: fail_count == 0,
            pass_count,
            warn_count,
            fail_count,
            checks: entries,
        };
        let rendered = match spec.format {
            DoctorFormat::Json => match serde_json::to_string_pretty(&payload) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            },
            DoctorFormat::Text => String::from(&payload),
        };
        println!("{rendered}");
        let exit_code = if payload.ok { 0 } else { 1 };
        commands.entity(entity).insert((
            payload,
            DoctorReportOutput(rendered),
            CliOutcome(Ok(exit_code)),
        ));
    }
}
