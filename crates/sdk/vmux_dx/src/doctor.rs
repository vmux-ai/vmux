use std::env;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::{CliArgOsValue, CliFlag, CliInvocation, CliOutcome};

use crate::Settings;
use crate::environment::ProcessEnvironment;
use crate::intake::{PrepareSet, ToolsPrepared};
use crate::policy::GIB;
use crate::repository::Checkout;

pub use model::{
    BrowserRuntimeProbe, BrowserRuntimeState, DoctorCheck, DoctorCheckDetail, DoctorCheckEntry,
    DoctorCheckKind, DoctorCheckStatus, DoctorEvaluated, DoctorFormat, DoctorParsed,
    DoctorProbeSnapshot, DoctorReport, DoctorReportOutput, DoctorSpec, StandaloneDoctor,
};

mod model;
mod probe;
#[cfg(test)]
mod tests;

pub const DEFAULT_DISK_WARN_GIB: u64 = 20;
pub const DEFAULT_DISK_FAIL_GIB: u64 = 5;

pub struct DoctorPlugin;

impl Plugin for DoctorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProcessEnvironment>()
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
            .add_systems(Update, probe.in_set(DoctorSet::Probe))
            .add_systems(
                Update,
                (tools, workspace).chain().in_set(DoctorSet::Evaluate),
            )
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

fn probe(
    requests: Query<
        (Entity, &DoctorSpec, Option<&Settings>),
        (Without<DoctorProbeSnapshot>, Without<CliOutcome>),
    >,
    process_env: Res<ProcessEnvironment>,
    mut commands: Commands,
) {
    for (entity, spec, settings) in &requests {
        let env = settings.map_or(&process_env.0, |item| &item.0);
        let snapshot = DoctorProbeSnapshot::from((spec.root.as_path(), env));
        commands.entity(entity).insert(snapshot);
    }
}

fn tools(
    requests: Query<
        (Entity, &DoctorProbeSnapshot),
        (Without<DoctorEvaluated>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, snapshot) in &requests {
        let toolchain = match (&snapshot.rustc_version, &snapshot.cargo_version) {
            (Some(rustc), Some(cargo)) => {
                (DoctorCheckStatus::Pass, format!("{rustc}; {cargo}"), None)
            }
            (None, Some(cargo)) => (
                DoctorCheckStatus::Fail,
                format!("rustc missing ({cargo} found)"),
                Some("Install Rust via https://rustup.rs".to_owned()),
            ),
            (Some(rustc), None) => (
                DoctorCheckStatus::Fail,
                format!("cargo missing ({rustc} found)"),
                Some("Install Rust via https://rustup.rs".to_owned()),
            ),
            (None, None) => (
                DoctorCheckStatus::Fail,
                "rustc and cargo are not available on PATH".to_owned(),
                Some("Install Rust via https://rustup.rs".to_owned()),
            ),
        };
        let dylint = match (&snapshot.nightly_toolchain, &snapshot.cargo_dylint_version) {
            (Some(nightly), Some(dylint)) => {
                (DoctorCheckStatus::Pass, format!("{nightly}; {dylint}"), None)
            }
            (Some(nightly), None) => (
                DoctorCheckStatus::Warn,
                format!("{nightly} found, but cargo-dylint is not installed"),
                Some("Run `cargo install cargo-dylint dylint-link`".to_owned()),
            ),
            (None, Some(dylint)) => (
                DoctorCheckStatus::Warn,
                format!("{dylint} found, but no nightly rustup toolchain is installed"),
                Some("Run `rustup toolchain install nightly`".to_owned()),
            ),
            (None, None) => (
                DoctorCheckStatus::Warn,
                "nightly toolchain and cargo-dylint not installed (required for ecs-lint)"
                    .to_owned(),
                Some(
                    "Run `rustup toolchain install nightly && cargo install cargo-dylint dylint-link`"
                        .to_owned(),
                ),
            ),
        };
        let browser = match snapshot.browser_runtime.state {
            BrowserRuntimeState::Ready => (
                DoctorCheckStatus::Pass,
                snapshot.browser_runtime.detail.clone(),
                None,
            ),
            BrowserRuntimeState::FallbackOnly => (
                DoctorCheckStatus::Warn,
                snapshot.browser_runtime.detail.clone(),
                snapshot.browser_runtime.remediation.clone(),
            ),
            BrowserRuntimeState::Unavailable => (
                DoctorCheckStatus::Fail,
                snapshot.browser_runtime.detail.clone(),
                snapshot.browser_runtime.remediation.clone(),
            ),
        };
        for (index, (kind, (status, summary, remediation))) in [
            (DoctorCheckKind::RustToolchain, toolchain),
            (DoctorCheckKind::NightlyDylint, dylint),
            (DoctorCheckKind::BrowserRuntime, browser),
        ]
        .into_iter()
        .enumerate()
        {
            commands.spawn((
                DoctorCheck,
                ChildOf(entity),
                Order(index as u32),
                kind,
                status,
                DoctorCheckDetail {
                    summary,
                    remediation,
                },
            ));
        }
    }
}

fn workspace(
    requests: Query<
        (Entity, &DoctorSpec, &DoctorProbeSnapshot),
        (Without<DoctorEvaluated>, Without<CliOutcome>),
    >,
    mut commands: Commands,
) {
    for (entity, spec, snapshot) in &requests {
        let hooks = if !snapshot.git_repo_detected {
            (
                DoctorCheckStatus::Warn,
                "Not inside a Git repository; pre-push hook check skipped".to_owned(),
                None,
            )
        } else if snapshot.git_pre_push_hook {
            (
                DoctorCheckStatus::Pass,
                "Git pre-push hook installed".to_owned(),
                None,
            )
        } else {
            (
                DoctorCheckStatus::Warn,
                "Git pre-push hook not installed".to_owned(),
                Some("Run `vmux internal setup-hooks`".to_owned()),
            )
        };
        let disk = match snapshot.disk_available_bytes {
            None => (
                DoctorCheckStatus::Warn,
                "Unable to determine available disk headroom".to_owned(),
                None,
            ),
            Some(bytes) => {
                let gib = bytes as f64 / GIB as f64;
                let fail_bytes = spec.disk_fail_gib.saturating_mul(GIB);
                let warn_bytes = spec.disk_warn_gib.saturating_mul(GIB);
                if bytes < fail_bytes {
                    (
                        DoctorCheckStatus::Fail,
                        format!(
                            "Low disk headroom: {gib:.1} GiB free (minimum {} GiB)",
                            spec.disk_fail_gib
                        ),
                        Some("Run `vmux cache clean --apply` to reclaim build storage".to_owned()),
                    )
                } else if bytes < warn_bytes {
                    (
                        DoctorCheckStatus::Warn,
                        format!(
                            "Moderate disk headroom: {gib:.1} GiB free (recommended >= {} GiB)",
                            spec.disk_warn_gib
                        ),
                        Some("Run `vmux cache clean --apply` to reclaim build storage".to_owned()),
                    )
                } else {
                    (
                        DoctorCheckStatus::Pass,
                        format!("{gib:.1} GiB available"),
                        None,
                    )
                }
            }
        };
        for (order, kind, (status, summary, remediation)) in [
            (3u32, DoctorCheckKind::GitHooks, hooks),
            (4u32, DoctorCheckKind::DiskHeadroom, disk),
        ] {
            commands.spawn((
                DoctorCheck,
                ChildOf(entity),
                Order(order),
                kind,
                status,
                DoctorCheckDetail {
                    summary,
                    remediation,
                },
            ));
        }
        commands.entity(entity).insert(DoctorEvaluated);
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
