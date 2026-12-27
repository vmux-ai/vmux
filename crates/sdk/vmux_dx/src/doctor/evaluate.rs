use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;
use vmux_ecs::cli::CliOutcome;

use super::{
    BrowserRuntimeState, DoctorCheck, DoctorCheckDetail, DoctorCheckKind, DoctorCheckStatus,
    DoctorEvaluated, DoctorProbeSnapshot, DoctorSet, DoctorSpec,
};
use crate::policy::GIB;

pub(super) struct EvaluatePlugin;

impl Plugin for EvaluatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (tools, workspace).chain().in_set(DoctorSet::Evaluate),
        );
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
