use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::CliOutcome;

use super::{
    CheckDemoRequest, CheckGate, CheckI18nRequest, CheckPlanned, CheckScope, CheckSet,
    CheckSpecRequest, CheckWorkspaceRequest, GateDiagnostics, GateKind, GateStatus,
};
use crate::Result;
use crate::ci_scope::{ScopeFilesQuery, ScopedPackages};
use vmux_dx::environment::Environment;

pub(super) struct ScopePlugin;

impl Plugin for ScopePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, resolve_workspace.in_set(CheckSet::Scope))
            .add_systems(
                Update,
                (plan_workspace, plan_i18n, plan_demo, plan_spec).in_set(CheckSet::Plan),
            );
    }
}

pub(super) struct ChangedFiles {
    pub(super) merge_base: Option<String>,
    pub(super) files: Vec<PathBuf>,
}

impl TryFrom<(&Path, &str)> for ChangedFiles {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from((root, base_ref): (&Path, &str)) -> Result<Self> {
        let env = Environment::current();
        let merge_base = {
            let mut command = env.command("git", root);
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
            let mut diff = env.command("git", root);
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
        let mut untracked = env.command("git", root);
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

fn resolve_workspace(
    requests: Query<
        '_,
        '_,
        (Entity, &'static CheckWorkspaceRequest),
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
            With<CheckWorkspaceRequest>,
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
    requests: Query<
        '_,
        '_,
        Entity,
        (
            With<CheckI18nRequest>,
            Without<CheckPlanned>,
            Without<CliOutcome>,
        ),
    >,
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
    requests: Query<
        '_,
        '_,
        Entity,
        (
            With<CheckDemoRequest>,
            Without<CheckPlanned>,
            Without<CliOutcome>,
        ),
    >,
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
    requests: Query<
        Entity,
        (
            With<CheckSpecRequest>,
            Without<CheckPlanned>,
            Without<CliOutcome>,
        ),
    >,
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
