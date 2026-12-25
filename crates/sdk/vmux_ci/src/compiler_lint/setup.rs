use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

use super::{
    CapacitySlot, Configuration, Directories, Lock, Outputs, Phase, RequestFilter, RequestRow,
    Step, ToolchainFile, VersionFile,
};
use crate::storage::compiler_lint_jobs::{Prepare, Read};
use vmux_dx::debug::jobs::{AcquireTarget, AcquiredLock, CaptureOutput};
use vmux_dx::debug::{Facts, Failed, IoWriter, Lease};
use vmux_dx::execution::Failure;
use vmux_dx::policy::Policy;
use vmux_dx::storage::Storage;

pub(super) struct SetupPlugin;

impl bevy_app::Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (read, configure, prepare, guard, capacity, acquire, adopt)
                .chain()
                .in_set(Step::Setup),
        );
    }
}

fn read(mut requests: Query<RequestRow, RequestFilter>, mut io: IoWriter, wake: Res<JobWake>) {
    for (entity, _, checkout, _, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Read {
            continue;
        }
        let dylint_path = vmux_dx::project_config::DxProjectConfig::load(&checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path);
        let Some(relative) = dylint_path else {
            io.commands.entity(entity).insert(vmux_dx::debug::Complete);
            *phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        let library = checkout.root.join(relative);
        let mut previous = None;
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            Read(library.join("rust-toolchain.toml")),
            ToolchainFile,
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            Read(library.join("tool-versions.toml")),
            VersionFile,
            false,
        );
        *phase = Phase::Configure;
        wake.0.wake_by_ref();
    }
}

fn configure(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    outputs: Outputs,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, mut settings, mut phase, _) in &mut requests {
        if *phase != Phase::Configure || facts.pending(entity) {
            continue;
        }
        let Some(toolchain) = outputs.bytes(&outputs.toolchain, entity) else {
            continue;
        };
        let Some(versions) = outputs.bytes(&outputs.versions, entity) else {
            continue;
        };
        let configuration = match Configuration::parse(&toolchain.0, &versions.0) {
            Ok(configuration) => configuration,
            Err(error) => {
                io.commands.entity(entity).insert(Failed(error));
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
            settings.0.remove(name);
        }
        let tools = vmux_dx::repository::CheckoutToolsRoot::from((checkout, &settings.0)).0;
        let mut paths = vec![tools.join(".vmux/dylint/bin")];
        let path = match settings.0.required("PATH") {
            Ok(path) => path,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::from_error(error)));
                continue;
            }
        };
        paths.extend(std::env::split_paths(path));
        let path = match std::env::join_paths(paths) {
            Ok(path) => path,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        settings.0.set("PATH", path);
        settings
            .0
            .set("CARGO_TARGET_DIR", tools.join(".vmux/lints"));
        settings.0.set("CARGO_INCREMENTAL", "0");
        settings
            .0
            .set("DYLINT_DRIVER_PATH", tools.join(".vmux/dylint-drivers"));
        let policy = match Policy::configured(&settings.0) {
            Ok(policy) => policy,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::from_error(error)));
                continue;
            }
        };
        io.commands
            .entity(entity)
            .insert((configuration, Storage::new(policy)));
        *phase = Phase::Prepare;
        wake.0.wake_by_ref();
    }
}

fn prepare(mut requests: Query<RequestRow, RequestFilter>, mut io: IoWriter, wake: Res<JobWake>) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Prepare {
            continue;
        }
        io.request(
            &mut sequence,
            entity,
            &mut None,
            Prepare {
                root: vmux_dx::repository::CheckoutToolsRoot::from((checkout, &settings.0)).0,
            },
            Directories,
            false,
        );
        *phase = Phase::GuardBefore;
        wake.0.wake_by_ref();
    }
}

fn guard(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    outputs: Outputs,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if !matches!(*phase, Phase::GuardBefore | Phase::GuardAfter) || facts.pending(entity) {
            continue;
        }
        if !outputs.prepared(entity) {
            continue;
        }
        let tools = vmux_dx::repository::CheckoutToolsRoot::from((checkout, &settings.0)).0;
        io.request(
            &mut sequence,
            entity,
            &mut None,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                "df".into(),
                vec!["-Pk".into(), tools.join(".vmux/lints").into_os_string()],
            ),
            CapacitySlot,
            false,
        );
        *phase = if *phase == Phase::GuardBefore {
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
    outputs: Outputs,
    storage: Query<&Storage>,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, _, _, mut phase, _) in &mut requests {
        if !matches!(*phase, Phase::CapacityBefore | Phase::CapacityAfter) || facts.pending(entity)
        {
            continue;
        }
        let (Some(output), Ok(storage)) = (outputs.capacity(entity), storage.get(entity)) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&output.0.stdout) else {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Invalid filesystem capacity")));
            continue;
        };
        let Some(blocks) = text
            .lines()
            .nth(1)
            .and_then(|line| line.split_whitespace().nth(3))
        else {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Invalid filesystem capacity")));
            continue;
        };
        let free = blocks
            .parse::<u64>()
            .ok()
            .and_then(|blocks| blocks.checked_mul(1024));
        let Some(free) = free else {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Invalid filesystem capacity")));
            continue;
        };
        if let Err(error) = storage.policy.check(free) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::from_error(error)));
            continue;
        }
        *phase = if *phase == Phase::CapacityBefore {
            Phase::Acquire
        } else {
            Phase::Toolchain
        };
        wake.0.wake_by_ref();
    }
}

fn acquire(mut requests: Query<RequestRow, RequestFilter>, mut io: IoWriter, wake: Res<JobWake>) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Acquire {
            continue;
        }
        let tools = vmux_dx::repository::CheckoutToolsRoot::from((checkout, &settings.0)).0;
        io.request(
            &mut sequence,
            entity,
            &mut None,
            AcquireTarget {
                root: checkout.root.clone(),
                target: tools.join(".vmux/lints"),
            },
            Lock,
            false,
        );
        *phase = Phase::Adopt;
        wake.0.wake_by_ref();
    }
}

fn adopt(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    outputs: Outputs,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, mut settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Adopt || facts.pending(entity) {
            continue;
        }
        let Some((child, lock)) = outputs.lock(entity) else {
            continue;
        };
        let tools = vmux_dx::repository::CheckoutToolsRoot::from((checkout, &settings.0)).0;
        io.commands
            .entity(entity)
            .insert(Lease(Some(lock.0.clone())));
        io.commands.entity(child).remove::<AcquiredLock>();
        settings
            .0
            .set("VMUX_TARGET_LOCK_TARGET", tools.join(".vmux/lints"));
        settings
            .0
            .set("VMUX_TARGET_LOCK_OWNER_PID", std::process::id().to_string());
        settings
            .0
            .set("VMUX_BUILD_STORAGE_TARGET", tools.join(".vmux/lints"));
        settings
            .0
            .set("VMUX_BUILD_STORAGE_ROOT", checkout.root.as_os_str());
        io.request(
            &mut sequence,
            entity,
            &mut None,
            Prepare { root: tools },
            Directories,
            false,
        );
        *phase = Phase::GuardAfter;
        wake.0.wake_by_ref();
    }
}
