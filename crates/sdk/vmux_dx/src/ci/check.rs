use std::env;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};

use crate::Stage;
use crate::ci::ci_scope::{ScopeFilesQuery, ScopedPackages};

use model::{ChangedFiles, RenderedReport};
pub use model::{
    CheckDemo, CheckExecuted, CheckFormat, CheckGate, CheckI18n, CheckJsonReport, CheckPlanned,
    CheckReportOutput, CheckScope, CheckSpec, CheckWorkspace, GateDiagnostics, GateJsonReport,
    GateKind, GateStatus,
};

mod demo;
mod execute;
pub mod i18n;
mod model;
pub mod spec;
mod spec_dag;
mod spec_schema;
#[cfg(test)]
mod tests;

pub struct CheckPlugin;

impl Plugin for CheckPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(execute::ExecutePlugin)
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
            .add_systems(Update, resolve_workspace.in_set(CheckSet::Scope))
            .add_systems(
                Update,
                (plan_workspace, plan_i18n, plan_demo, plan_spec).in_set(CheckSet::Plan),
            )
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

fn parse(
    requests: Query<
        '_,
        '_,
        (Entity, &'static CliInvocation),
        (Without<CheckFormat>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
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
            .map_or_else(env::current_dir, Ok)
        {
            Ok(root) => root,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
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
                    CheckWorkspace {
                        root,
                        scope_all,
                        json,
                        base_ref,
                    },
                ));
            }
            "dx.check.i18n" => {
                commands
                    .entity(entity)
                    .insert((CheckFormat { json, mode: "i18n" }, CheckI18n { root, json }));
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
                    CheckDemo {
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
                        .insert(CliOutcome(Err("Missing spec markdown file path".into())));
                    continue;
                };
                let candidate = PathBuf::from(file);
                let path = if candidate.is_absolute() {
                    candidate
                } else {
                    root.join(candidate)
                };
                commands
                    .entity(entity)
                    .insert((CheckFormat { json, mode: "spec" }, CheckSpec { path, json }));
            }
            _ => {}
        }
    }
}

fn resolve_workspace(
    requests: Query<
        '_,
        '_,
        (Entity, &'static CheckWorkspace),
        (Without<CheckScope>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        if request.scope_all {
            commands.entity(entity).insert(CheckScope {
                full_workspace: true,
                base_ref: request.base_ref.clone(),
                changed_files: Vec::new(),
                test_packages: Vec::new(),
                lint_packages: Vec::new(),
            });
            continue;
        }
        let changed =
            match ChangedFiles::try_from((request.root.as_path(), request.base_ref.as_str())) {
                Ok(changed) => changed,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                    continue;
                }
            };
        let resolved = if changed.merge_base.is_none() && changed.files.is_empty() {
            Ok(ScopedPackages {
                full_workspace: true,
                base_ref: request.base_ref.clone(),
                changed_files: Vec::new(),
                test_packages: Vec::new(),
                lint_packages: Vec::new(),
            })
        } else {
            ScopedPackages::try_from(ScopeFilesQuery {
                root: request.root.as_path(),
                base_ref: request.base_ref.as_str(),
                merge_base: changed.merge_base.as_deref(),
                files: &changed.files,
            })
        };
        match resolved {
            Ok(scoped) => {
                commands.entity(entity).insert(CheckScope {
                    full_workspace: scoped.full_workspace,
                    base_ref: scoped.base_ref,
                    changed_files: scoped.changed_files,
                    test_packages: scoped.test_packages,
                    lint_packages: scoped.lint_packages,
                });
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
            }
        }
    }
}

fn plan_workspace(
    requests: Query<
        '_,
        '_,
        (Entity, &'static CheckScope),
        (
            With<CheckWorkspace>,
            Without<CheckPlanned>,
            Without<CliOutcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, _scope) in &requests {
        let gates = [
            GateKind::Fmt,
            GateKind::Test,
            GateKind::Clippy,
            GateKind::EcsLint,
            GateKind::Conventions,
            GateKind::Policy,
            GateKind::I18n,
        ];
        for (index, kind) in gates.into_iter().enumerate() {
            commands.spawn((
                CheckGate,
                ChildOf(entity),
                Order(index as u32),
                kind,
                GateStatus::Pending,
                GateDiagnostics::default(),
            ));
        }
        commands.entity(entity).insert(CheckPlanned);
    }
}

fn plan_i18n(
    requests: Query<'_, '_, Entity, (With<CheckI18n>, Without<CheckPlanned>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for entity in &requests {
        commands.spawn((
            CheckGate,
            ChildOf(entity),
            Order(0),
            GateKind::I18n,
            GateStatus::Pending,
            GateDiagnostics::default(),
        ));
        commands
            .entity(entity)
            .insert((CheckScope::default(), CheckPlanned));
    }
}

fn plan_demo(
    requests: Query<'_, '_, Entity, (With<CheckDemo>, Without<CheckPlanned>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for entity in &requests {
        commands.spawn((
            CheckGate,
            ChildOf(entity),
            Order(0),
            GateKind::Demo,
            GateStatus::Pending,
            GateDiagnostics::default(),
        ));
        commands
            .entity(entity)
            .insert((CheckScope::default(), CheckPlanned));
    }
}

fn plan_spec(
    requests: Query<Entity, (With<CheckSpec>, Without<CheckPlanned>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for entity in &requests {
        commands.spawn((
            CheckGate,
            ChildOf(entity),
            Order(0),
            GateKind::Spec,
            GateStatus::Pending,
            GateDiagnostics::default(),
        ));
        commands
            .entity(entity)
            .insert((CheckScope::default(), CheckPlanned));
    }
}

fn report(
    requests: Query<
        '_,
        '_,
        (Entity, &'static CheckFormat, &'static CheckScope),
        (With<CheckExecuted>, Without<CliOutcome>),
    >,
    gates: Query<
        '_,
        '_,
        (
            &'static ChildOf,
            &'static Order,
            &'static GateKind,
            &'static GateStatus,
            &'static GateDiagnostics,
        ),
        With<CheckGate>,
    >,
    mut commands: Commands,
) {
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
                        .insert(CliOutcome(Err(error.to_string())));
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
            .insert((CheckReportOutput(rendered), CliOutcome(Ok(code))));
    }
}
