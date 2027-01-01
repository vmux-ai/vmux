use std::env;
use std::process;
use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState, Order};

use super::{
    CapacitySlot, Configuration, Directories, Lock, Phase, RequestFilter, RequestRow, Step,
    ToolchainFile, VersionFile,
};
use crate::ci::storage::compiler_lint_jobs::{Prepare, Read};
use crate::debug::jobs::{AcquireTarget, AcquiredLock, CaptureOutput, Done, FileBytes, ToolOutput};
use crate::debug::{Complete, Facts, Failed, Io, IoRequest, Lease};
use crate::environment::RequiredEnvVar;
use crate::execution::Failure;
use crate::policy::Policy;
use crate::project_config::DxProjectConfig;
use crate::repository::CheckoutToolsRoot;
use crate::storage::Storage;
use std::ffi::OsStr;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SetupPhase {
    Configure,
    Acquire,
}

pub(super) struct SetupPlugin;

impl bevy_app::Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (SetupPhase::Configure, SetupPhase::Acquire)
                .chain()
                .in_set(Step::Setup),
        )
        .add_systems(
            Update,
            (read, configure, prepare, guard)
                .chain()
                .in_set(SetupPhase::Configure),
        )
        .add_systems(
            Update,
            (capacity, acquire, adopt)
                .chain()
                .in_set(SetupPhase::Acquire),
        );
    }
}

fn read(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Read {
            continue;
        }
        let dylint_path = DxProjectConfig::try_from(&row.checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path);
        let Some(relative) = dylint_path else {
            commands.entity(row.entity).insert(Complete);
            *row.phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        let library = row.checkout.root.join(relative);
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *row.sequence,
                    row.entity,
                    None,
                    Read(library.join("rust-toolchain.toml")),
                    ToolchainFile,
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            previous,
            Read(library.join("tool-versions.toml")),
            VersionFile,
        )));
        *row.phase = Phase::Configure;
        wake.0.wake_by_ref();
    }
}

fn configure(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    toolchain_files: Query<
        (&FileBytes, &ChildOf, &Order, &OperationState),
        (With<Io>, With<Read>, With<ToolchainFile>),
    >,
    version_files: Query<
        (&FileBytes, &ChildOf, &Order, &OperationState),
        (With<Io>, With<Read>, With<VersionFile>),
    >,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Configure || facts.pending(row.entity) {
            continue;
        }
        let Some((toolchain, _)) = toolchain_files
            .iter()
            .filter(|(_, parent, _, state)| {
                parent.parent() == row.entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, _, order, _)| order.0)
            .map(|(value, _, order, _)| (value, order.0))
        else {
            continue;
        };
        let Some((versions, _)) = version_files
            .iter()
            .filter(|(_, parent, _, state)| {
                parent.parent() == row.entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, _, order, _)| order.0)
            .map(|(value, _, order, _)| (value, order.0))
        else {
            continue;
        };
        let configuration =
            match Configuration::try_from((toolchain.0.as_slice(), versions.0.as_slice())) {
                Ok(configuration) => configuration,
                Err(error) => {
                    commands.entity(row.entity).insert(Failed(error));
                    continue;
                }
            };
        for name in [
            "CARGO_BUILD_TARGET",
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
        ] {
            row.settings.0.values.remove(OsStr::new(name));
        }
        let tools = CheckoutToolsRoot::from((row.checkout, &row.settings.0)).0;
        let mut paths = vec![tools.join(".vmux/dylint/bin")];
        let path = match RequiredEnvVar::try_from((&row.settings.0, "PATH")).map(|v| v.0) {
            Ok(path) => path,
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(Failed(Failure::from(error)));
                continue;
            }
        };
        paths.extend(env::split_paths(path));
        let path = match env::join_paths(paths) {
            Ok(path) => path,
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        row.settings.0.values.insert(("PATH").into(), path);
        row.settings.0.values.insert(
            ("CARGO_TARGET_DIR").into(),
            (tools.join(".vmux/lints")).into(),
        );
        row.settings
            .0
            .values
            .insert(("CARGO_INCREMENTAL").into(), ("0").into());
        row.settings.0.values.insert(
            ("DYLINT_DRIVER_PATH").into(),
            (tools.join(".vmux/dylint-drivers")).into(),
        );
        let policy = match Policy::try_from(&row.settings.0) {
            Ok(policy) => policy,
            Err(error) => {
                commands
                    .entity(row.entity)
                    .insert(Failed(Failure::from(error)));
                continue;
            }
        };
        commands
            .entity(row.entity)
            .insert((configuration, Storage::from(policy)));
        *row.phase = Phase::Prepare;
        wake.0.wake_by_ref();
    }
}

fn prepare(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Prepare {
            continue;
        }
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            None,
            Prepare {
                root: CheckoutToolsRoot::from((row.checkout, &row.settings.0)).0,
            },
            Directories,
        )));
        *row.phase = Phase::GuardBefore;
        wake.0.wake_by_ref();
    }
}

fn guard(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    directories: Query<
        (&ChildOf, &OperationState),
        (With<Io>, With<Prepare>, With<Directories>, With<Done>),
    >,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if !matches!(*row.phase, Phase::GuardBefore | Phase::GuardAfter)
            || facts.pending(row.entity)
        {
            continue;
        }
        if !directories.iter().any(|(parent, state)| {
            parent.parent() == row.entity && *state == OperationState::Succeeded
        }) {
            continue;
        }
        let tools = CheckoutToolsRoot::from((row.checkout, &row.settings.0)).0;
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            None,
            CaptureOutput::from((
                &row.settings.0,
                &row.checkout.root,
                "df".into(),
                vec!["-Pk".into(), tools.join(".vmux/lints").into_os_string()],
            )),
            CapacitySlot,
        )));
        *row.phase = if *row.phase == Phase::GuardBefore {
            Phase::CapacityBefore
        } else {
            Phase::CapacityAfter
        };
        wake.0.wake_by_ref();
    }
}

fn capacity(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    capacities: Query<
        (&ToolOutput, &ChildOf, &Order, &OperationState),
        (With<Io>, With<CapacitySlot>),
    >,
    storage: Query<&Storage>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if !matches!(*row.phase, Phase::CapacityBefore | Phase::CapacityAfter)
            || facts.pending(row.entity)
        {
            continue;
        }
        let latest = capacities
            .iter()
            .filter(|(_, parent, _, state)| {
                parent.parent() == row.entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, _, order, _)| order.0)
            .map(|(value, _, _, _)| value);
        let (Some(output), Ok(storage)) = (latest, storage.get(row.entity)) else {
            continue;
        };
        let Ok(text) = str::from_utf8(&output.0.stdout) else {
            commands
                .entity(row.entity)
                .insert(Failed(Failure::from("Invalid filesystem capacity")));
            continue;
        };
        let Some(blocks) = text
            .lines()
            .nth(1)
            .and_then(|line| line.split_whitespace().nth(3))
        else {
            commands
                .entity(row.entity)
                .insert(Failed(Failure::from("Invalid filesystem capacity")));
            continue;
        };
        let free = blocks
            .parse::<u64>()
            .ok()
            .and_then(|blocks| blocks.checked_mul(1024));
        let Some(free) = free else {
            commands
                .entity(row.entity)
                .insert(Failed(Failure::from("Invalid filesystem capacity")));
            continue;
        };
        if free < storage.policy.minimum {
            commands
                .entity(row.entity)
                .insert(Failed(Failure::from(format!(
                    "Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply",
                    storage.policy.minimum as f64 / crate::policy::GIB as f64
                ))));
            continue;
        }
        *row.phase = if *row.phase == Phase::CapacityBefore {
            Phase::Acquire
        } else {
            Phase::Toolchain
        };
        wake.0.wake_by_ref();
    }
}

fn acquire(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Acquire {
            continue;
        }
        let tools = CheckoutToolsRoot::from((row.checkout, &row.settings.0)).0;
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            None,
            AcquireTarget {
                root: row.checkout.root.clone(),
                target: tools.join(".vmux/lints"),
            },
            Lock,
        )));
        *row.phase = Phase::Adopt;
        wake.0.wake_by_ref();
    }
}

fn adopt(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    locks: Query<
        (Entity, &AcquiredLock, &ChildOf, &Order, &OperationState),
        (With<Io>, With<Lock>),
    >,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Adopt || facts.pending(row.entity) {
            continue;
        }
        let Some((child, lock, _, _, _)) = locks
            .iter()
            .filter(|(_, _, parent, _, state)| {
                parent.parent() == row.entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, _, _, order, _)| order.0)
        else {
            continue;
        };
        let tools = CheckoutToolsRoot::from((row.checkout, &row.settings.0)).0;
        commands
            .entity(row.entity)
            .insert(Lease(Some(lock.0.clone())));
        commands.entity(child).remove::<AcquiredLock>();
        row.settings.0.values.insert(
            ("VMUX_TARGET_LOCK_TARGET").into(),
            (tools.join(".vmux/lints")).into(),
        );
        row.settings.0.values.insert(
            ("VMUX_TARGET_LOCK_OWNER_PID").into(),
            (process::id().to_string()).into(),
        );
        row.settings.0.values.insert(
            ("VMUX_BUILD_STORAGE_TARGET").into(),
            (tools.join(".vmux/lints")).into(),
        );
        row.settings.0.values.insert(
            ("VMUX_BUILD_STORAGE_ROOT").into(),
            (row.checkout.root.as_os_str()).into(),
        );
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            None,
            Prepare { root: tools },
            Directories,
        )));
        *row.phase = Phase::GuardAfter;
        wake.0.wake_by_ref();
    }
}
