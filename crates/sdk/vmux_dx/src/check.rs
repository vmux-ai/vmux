use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::Order;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliResult};

use crate::Stage;

mod demo;
mod execute;
pub mod i18n;
mod scope;
pub mod spec;
mod spec_dag;
#[cfg(test)]
mod tests;

pub struct CheckPlugin;

impl Plugin for CheckPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((scope::ScopePlugin, execute::ExecutePlugin))
            .configure_sets(
                Update,
                (
                    CheckSet::Parse,
                    CheckSet::Scope,
                    CheckSet::Plan,
                    CheckSet::Execute,
                    CheckSet::Report,
                )
                    .chain()
                    .before(Stage::Initialize),
            )
            .add_systems(Update, parse.in_set(CheckSet::Parse))
            .add_systems(Update, report.in_set(CheckSet::Report));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CheckSet {
    Parse,
    Scope,
    Plan,
    Execute,
    Report,
}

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
pub struct CheckWorkspaceRequest {
    pub root: PathBuf,
    pub scope_all: bool,
    pub json: bool,
    pub base_ref: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckI18nRequest {
    pub root: PathBuf,
    pub json: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckDemoRequest {
    pub root: PathBuf,
    pub json: bool,
    pub spec: Option<PathBuf>,
    pub demos_ron: Option<PathBuf>,
    pub only: Option<String>,
    pub check_stale: bool,
    pub warn_only: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CheckSpecRequest {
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

struct RenderedReport(String);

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

type ParseRequests<'w, 's> =
    Query<'w, 's, (Entity, &'static CliInvocation), (Without<CheckFormat>, Without<CliResult>)>;

type ReportRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static CheckFormat, &'static CheckScope),
    (With<CheckExecuted>, Without<CliResult>),
>;

type ReportGates<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        &'static Order,
        &'static GateKind,
        &'static GateStatus,
        &'static GateDiagnostics,
    ),
    With<CheckGate>,
>;

fn parse(requests: ParseRequests<'_, '_>, mut commands: Commands) {
    for (entity, invocation) in &requests {
        if !matches!(
            invocation.command.as_str(),
            "dx.check" | "dx.check.i18n" | "dx.check.demo" | "dx.check.spec"
        ) {
            continue;
        }
        let root = match CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)
        {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
        };
        let json = CliFlag::from((invocation, "json")).0;
        match invocation.command.as_str() {
            "dx.check" => {
                let scope_all = CliFlag::from((invocation, "all")).0;
                let base_ref = CliArgValue::from((invocation, "base"))
                    .0
                    .unwrap_or("origin/main")
                    .to_owned();
                commands.entity(entity).insert((
                    CheckFormat {
                        json,
                        mode: "workspace",
                    },
                    CheckWorkspaceRequest {
                        root,
                        scope_all,
                        json,
                        base_ref,
                    },
                ));
            }
            "dx.check.i18n" => {
                commands.entity(entity).insert((
                    CheckFormat { json, mode: "i18n" },
                    CheckI18nRequest { root, json },
                ));
            }
            "dx.check.demo" => {
                let spec = CliArgOsValue::from((invocation, "spec"))
                    .0
                    .map(PathBuf::from);
                let demos_ron = CliArgOsValue::from((invocation, "demos-ron"))
                    .0
                    .map(PathBuf::from);
                let only = CliArgValue::from((invocation, "only")).0.map(str::to_owned);
                let check_stale = CliFlag::from((invocation, "check-stale")).0;
                let warn_only = CliFlag::from((invocation, "warn-only")).0;
                commands.entity(entity).insert((
                    CheckFormat { json, mode: "demo" },
                    CheckDemoRequest {
                        root,
                        json,
                        spec,
                        demos_ron,
                        only,
                        check_stale,
                        warn_only,
                    },
                ));
            }
            "dx.check.spec" => {
                let Some(file) = CliArgOsValue::from((invocation, "file")).0 else {
                    commands
                        .entity(entity)
                        .insert(CliResult(Err("Missing spec markdown file path".into())));
                    continue;
                };
                let candidate = PathBuf::from(file);
                let path = if candidate.is_absolute() {
                    candidate
                } else {
                    root.join(candidate)
                };
                commands.entity(entity).insert((
                    CheckFormat { json, mode: "spec" },
                    CheckSpecRequest { path, json },
                ));
            }
            _ => {}
        }
    }
}

fn report(requests: ReportRequests<'_, '_>, gates: ReportGates<'_, '_>, mut commands: Commands) {
    for (entity, format, scope) in &requests {
        let mut owned: Vec<_> = gates
            .iter()
            .filter(|(parent, _, _, _, _)| parent.parent() == entity)
            .collect();
        owned.sort_by_key(|(_, order, _, _, _)| order.0);

        let mut entries = Vec::with_capacity(owned.len());
        let mut total_duration_ms = 0u64;
        let mut all_ok = true;
        for (_, _, kind, status, diagnostics) in owned {
            total_duration_ms += diagnostics.duration_ms;
            if *status == GateStatus::Failed {
                all_ok = false;
            }
            entries.push(GateJsonReport {
                gate: *kind,
                status: *status,
                duration_ms: diagnostics.duration_ms,
                summary: diagnostics.summary.clone(),
                details: diagnostics.details.clone(),
            });
        }

        let payload = CheckJsonReport {
            ok: all_ok,
            mode: format.mode.to_owned(),
            scope: scope.clone(),
            total_duration_ms,
            gates: entries,
        };
        let rendered = if format.json {
            match serde_json::to_string_pretty(&payload) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliResult(Err(error.to_string())));
                    continue;
                }
            }
        } else {
            RenderedReport::from(&payload).0
        };
        println!("{rendered}");
        let code = if all_ok { 0 } else { 1 };
        commands
            .entity(entity)
            .insert((CheckReportOutput(rendered), CliResult(Ok(code))));
    }
}
