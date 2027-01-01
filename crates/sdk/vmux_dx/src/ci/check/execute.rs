use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::CliOutcome;
use vmux_ecs::time::{Clock, Instant};

use super::demo::DemoValidation;
use super::i18n::I18nAuditReport;
use super::spec::SpecValidation;
use super::{
    CheckDemo, CheckExecuted, CheckGate, CheckI18n, CheckPlanned, CheckScope, CheckSet, CheckSpec,
    CheckWorkspace, GateDiagnostics, GateKind, GateStatus,
};
use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::repository::ConfiguredTarget;
use crate::target_lock::TargetLock;
use std::process::Command;

pub(super) struct ExecutePlugin;

impl Plugin for ExecutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (run_workspace, run_i18n, run_demo, run_spec).in_set(CheckSet::Execute),
        );
    }
}

const MAX_DIAGNOSTIC_LINES: usize = 40;

struct CommandOutcome {
    status: GateStatus,
    summary: String,
    details: Vec<String>,
}

struct CargoGateArgs<'a> {
    root: &'a Path,
    env: &'a Environment,
    args: Vec<String>,
    label: &'static str,
}

impl From<CargoGateArgs<'_>> for CommandOutcome {
    fn from(input: CargoGateArgs<'_>) -> Self {
        let cargo = EnvVar::from((&input.env, "CARGO_BIN"))
            .0
            .unwrap_or_else(|| OsStr::new("cargo"))
            .to_owned();
        let mut command = Command::from(CommandSpec(&input.env, cargo, input.root));
        command.args(&input.args);
        match command.output() {
            Ok(output) if output.status.success() => Self {
                status: GateStatus::Passed,
                summary: format!("{} passed", input.label),
                details: Vec::new(),
            },
            Ok(output) => {
                let details =
                    TailLines::from((output.stdout.as_slice(), output.stderr.as_slice())).0;
                Self {
                    status: GateStatus::Failed,
                    summary: format!(
                        "{} failed (exit {})",
                        input.label,
                        output.status.code().unwrap_or(1)
                    ),
                    details,
                }
            }
            Err(error) => Self {
                status: GateStatus::Failed,
                summary: format!("{} failed to spawn: {error}", input.label),
                details: Vec::new(),
            },
        }
    }
}

struct EcsLintArgs<'a> {
    root: &'a Path,
    env: &'a Environment,
    scope: &'a CheckScope,
}

impl From<EcsLintArgs<'_>> for CommandOutcome {
    fn from(input: EcsLintArgs<'_>) -> Self {
        if !input.scope.full_workspace && input.scope.lint_packages.is_empty() {
            return Self {
                status: GateStatus::Skipped,
                summary: "no changed Rust crates".into(),
                details: Vec::new(),
            };
        }
        let exe = match env::current_exe() {
            Ok(path) => path,
            Err(error) => {
                return Self {
                    status: GateStatus::Failed,
                    summary: format!("ecs-lint failed to locate vmux binary: {error}"),
                    details: Vec::new(),
                };
            }
        };
        let mut command = Command::from(CommandSpec(&input.env, exe, input.root));
        command
            .args(["internal", "ecs-lint", "--root"])
            .arg(input.root)
            .args(["--", "--locked"]);
        if input.scope.full_workspace {
            command.arg("--workspace");
        } else {
            for package in &input.scope.lint_packages {
                command.args(["-p", package.as_str()]);
            }
        }
        command.arg("--all-targets");
        match command.output() {
            Ok(output) if output.status.success() => Self {
                status: GateStatus::Passed,
                summary: "ecs-lint passed".into(),
                details: Vec::new(),
            },
            Ok(output) => Self {
                status: GateStatus::Failed,
                summary: format!(
                    "ecs-lint failed (exit {})",
                    output.status.code().unwrap_or(1)
                ),
                details: TailLines::from((output.stdout.as_slice(), output.stderr.as_slice())).0,
            },
            Err(error) => Self {
                status: GateStatus::Failed,
                summary: format!("ecs-lint failed to spawn: {error}"),
                details: Vec::new(),
            },
        }
    }
}

struct TailLines(Vec<String>);

impl From<(&[u8], &[u8])> for TailLines {
    fn from((stdout, stderr): (&[u8], &[u8])) -> Self {
        let mut lines = Vec::new();
        for chunk in [stderr, stdout] {
            let text = String::from_utf8_lossy(chunk);
            for line in text.lines() {
                if !line.trim().is_empty() {
                    lines.push(line.to_owned());
                }
            }
        }
        if lines.len() > MAX_DIAGNOSTIC_LINES {
            let start = lines.len() - MAX_DIAGNOSTIC_LINES;
            lines = lines.split_off(start);
        }
        Self(lines)
    }
}

struct I18nGateOutcome(CommandOutcome);

impl From<&Path> for I18nGateOutcome {
    fn from(root: &Path) -> Self {
        match I18nAuditReport::try_from(root) {
            Ok(report) if report.ok => {
                let locales: usize = report.catalogs.iter().map(|c| c.locales_checked).sum();
                let keys: usize = report.catalogs.iter().map(|c| c.reference_keys).sum();
                Self(CommandOutcome {
                    status: GateStatus::Passed,
                    summary: format!(
                        "{} catalog(s), {locales} locale files, {keys} keys aligned with en-US",
                        report.catalogs.len()
                    ),
                    details: Vec::new(),
                })
            }
            Ok(report) => Self(CommandOutcome {
                status: GateStatus::Failed,
                summary: format!(
                    "i18n parity failed with {} diagnostic(s)",
                    report.diagnostics.len()
                ),
                details: report.diagnostics,
            }),
            Err(error) => Self(CommandOutcome {
                status: GateStatus::Failed,
                summary: error.to_string(),
                details: Vec::new(),
            }),
        }
    }
}

struct ScopedCargoPlan(Option<(&'static str, Vec<String>)>);

impl From<(GateKind, &CheckScope)> for ScopedCargoPlan {
    fn from((kind, scope): (GateKind, &CheckScope)) -> Self {
        let package_args = |packages: &[String]| -> Vec<String> {
            let mut out = Vec::with_capacity(packages.len() * 2);
            for package in packages {
                out.push("-p".into());
                out.push(package.clone());
            }
            out
        };
        match kind {
            GateKind::Fmt => {
                if !scope.full_workspace && scope.lint_packages.is_empty() {
                    return Self(None);
                }
                let mut args = vec!["fmt".into()];
                if scope.full_workspace {
                    args.push("--all".into());
                } else {
                    args.extend(package_args(&scope.lint_packages));
                }
                args.extend(["--".into(), "--check".into()]);
                Self(Some(("fmt", args)))
            }
            GateKind::Test => {
                if !scope.full_workspace && scope.test_packages.is_empty() {
                    return Self(None);
                }
                let mut args = vec!["test".into(), "--locked".into()];
                if scope.full_workspace {
                    args.push("--workspace".into());
                } else {
                    args.extend(package_args(&scope.test_packages));
                }
                args.push("--lib".into());
                Self(Some(("test", args)))
            }
            GateKind::Clippy => {
                if !scope.full_workspace && scope.lint_packages.is_empty() {
                    return Self(None);
                }
                let mut args = vec!["clippy".into(), "--locked".into()];
                if scope.full_workspace {
                    args.push("--workspace".into());
                } else {
                    args.extend(package_args(&scope.lint_packages));
                }
                args.extend([
                    "--all-targets".into(),
                    "--".into(),
                    "-D".into(),
                    "warnings".into(),
                ]);
                Self(Some(("clippy", args)))
            }
            GateKind::Conventions => Self(Some((
                "conventions",
                [
                    "test",
                    "--locked",
                    "-p",
                    "vmux_dx",
                    "--no-default-features",
                    "--test",
                    "conventions",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            ))),
            GateKind::Policy => Self(Some((
                "policy",
                [
                    "test",
                    "--locked",
                    "-p",
                    "vmux_dx",
                    "--no-default-features",
                    "--test",
                    "policy",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            ))),
            GateKind::EcsLint | GateKind::I18n | GateKind::Demo | GateKind::Spec => Self(None),
        }
    }
}

struct GateExecution<'a> {
    root: &'a Path,
    scope: &'a CheckScope,
    env: &'a Environment,
    kind: GateKind,
}

impl From<GateExecution<'_>> for CommandOutcome {
    fn from(exec: GateExecution<'_>) -> Self {
        match exec.kind {
            GateKind::EcsLint => EcsLintArgs {
                root: exec.root,
                env: exec.env,
                scope: exec.scope,
            }
            .into(),
            GateKind::I18n => I18nGateOutcome::from(exec.root).0,
            GateKind::Demo => Self {
                status: GateStatus::Skipped,
                summary: "demo gate runs via `vmux check demo`".into(),
                details: Vec::new(),
            },
            GateKind::Spec => Self {
                status: GateStatus::Skipped,
                summary: "spec gate runs via `vmux check spec <file>`".into(),
                details: Vec::new(),
            },
            kind => match ScopedCargoPlan::from((kind, exec.scope)).0 {
                Some((label, args)) => CargoGateArgs {
                    root: exec.root,
                    env: exec.env,
                    args,
                    label,
                }
                .into(),
                None => Self {
                    status: GateStatus::Skipped,
                    summary: "no changed Rust crates".into(),
                    details: Vec::new(),
                },
            },
        }
    }
}

struct TargetLockPath(PathBuf);

impl TryFrom<(&Path, &Environment)> for TargetLockPath {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, env): (&Path, &Environment)) -> Result<Self> {
        let configured = ConfiguredTarget::try_from((
            root,
            EnvVar::from((&env, "CARGO_TARGET_DIR")).0,
            EnvVar::from((&env, "CARGO_BUILD_TARGET")).0,
        ))?;
        Ok(Self(configured.target))
    }
}

fn run_workspace(
    requests: Query<
        (Entity, &CheckWorkspace, &CheckScope),
        (
            With<CheckPlanned>,
            Without<CheckExecuted>,
            Without<CliOutcome>,
        ),
    >,
    mut gates: Query<
        (
            &ChildOf,
            &Order,
            &GateKind,
            &mut GateStatus,
            &mut GateDiagnostics,
        ),
        With<CheckGate>,
    >,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let clock = clock.map(|c| c.clone()).unwrap_or_default();
    for (entity, request, scope) in &requests {
        let mut env = Environment::default();
        let target = match TargetLockPath::try_from((request.root.as_path(), &env)) {
            Ok(TargetLockPath(path)) => path,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        env.values
            .insert(("CARGO_TARGET_DIR").into(), (target.as_os_str()).into());
        let lock = match TargetLock::try_from((&request.root, &target)) {
            Ok(lock) => lock,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let mut owned: Vec<_> = gates
            .iter_mut()
            .filter(|(parent, _, _, _, _)| parent.parent() == entity)
            .collect();
        owned.sort_by_key(|(_, order, _, _, _)| order.0);
        for (_, _, kind, mut status, mut diagnostics) in owned {
            let started = Instant::from(&clock);
            let outcome = CommandOutcome::from(GateExecution {
                root: &request.root,
                scope,
                env: &env,
                kind: *kind,
            });
            *status = outcome.status;
            diagnostics.summary = outcome.summary;
            diagnostics.duration_ms = Instant::from(&clock)
                .saturating_duration_since(started)
                .as_millis() as u64;
            diagnostics.details = outcome.details;
        }
        drop(lock);
        commands.entity(entity).insert(CheckExecuted);
    }
}

fn run_i18n(
    requests: Query<
        (Entity, &CheckI18n),
        (
            With<CheckPlanned>,
            Without<CheckExecuted>,
            Without<CliOutcome>,
        ),
    >,
    mut gates: Query<(&ChildOf, &mut GateStatus, &mut GateDiagnostics), With<CheckGate>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let clock = clock.map(|c| c.clone()).unwrap_or_default();
    for (entity, request) in &requests {
        for (parent, mut status, mut diagnostics) in &mut gates {
            if parent.parent() != entity {
                continue;
            }
            let started = Instant::from(&clock);
            let outcome = I18nGateOutcome::from(request.root.as_path()).0;
            *status = outcome.status;
            diagnostics.summary = outcome.summary;
            diagnostics.duration_ms = Instant::from(&clock)
                .saturating_duration_since(started)
                .as_millis() as u64;
            diagnostics.details = outcome.details;
        }
        commands.entity(entity).insert(CheckExecuted);
    }
}

fn run_demo(
    requests: Query<
        (Entity, &CheckDemo),
        (
            With<CheckPlanned>,
            Without<CheckExecuted>,
            Without<CliOutcome>,
        ),
    >,
    mut gates: Query<(&ChildOf, &mut GateStatus, &mut GateDiagnostics), With<CheckGate>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let clock = clock.map(|c| c.clone()).unwrap_or_default();
    for (entity, request) in &requests {
        for (parent, mut status, mut diagnostics) in &mut gates {
            if parent.parent() != entity {
                continue;
            }
            let started = Instant::from(&clock);
            let outcome = DemoValidation::from(request);
            *status = outcome.status;
            diagnostics.summary = outcome.summary;
            diagnostics.duration_ms = Instant::from(&clock)
                .saturating_duration_since(started)
                .as_millis() as u64;
            diagnostics.details = outcome.details;
        }
        commands.entity(entity).insert(CheckExecuted);
    }
}

fn run_spec(
    requests: Query<
        (Entity, &CheckSpec),
        (
            With<CheckPlanned>,
            Without<CheckExecuted>,
            Without<CliOutcome>,
        ),
    >,
    mut gates: Query<(&ChildOf, &mut GateStatus, &mut GateDiagnostics), With<CheckGate>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let clock = clock.map(|c| c.clone()).unwrap_or_default();
    for (entity, request) in &requests {
        for (parent, mut status, mut diagnostics) in &mut gates {
            if parent.parent() != entity {
                continue;
            }
            let started = Instant::from(&clock);
            let outcome = SpecValidation::from(request.path.as_path());
            *status = outcome.status;
            diagnostics.summary = outcome.summary;
            diagnostics.duration_ms = Instant::from(&clock)
                .saturating_duration_since(started)
                .as_millis() as u64;
            diagnostics.details = outcome.details;
        }
        commands.entity(entity).insert(CheckExecuted);
    }
}
