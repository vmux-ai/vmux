use super::super::device::{Axe, SimulatorDevice};
use super::{
    AttachedRoute, Attaching, Attempt, AttemptAxe, AttemptDevice, Available, Boot, BootReady,
    Booted, Busy, Candidates, Failure, NativePaths, NativeTask, Phase, Probe, ProvisionSet,
    Reported, Selecting,
};
use crate::url::IosVersion;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::process::Command;
use vmux_ecs::{JobWake, OperationState, Order};

pub(super) struct AttachmentProvisionPlugin;

impl Plugin for AttachmentProvisionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                probe,
                materialize
                    .run_if(any_with_component::<Booted>.or_else(any_with_component::<Available>)),
                select.run_if(any_with_component::<Selecting>),
                boot.run_if(any_with_component::<Boot>),
                wait_boot.run_if(any_with_component::<BootReady>),
            )
                .chain()
                .in_set(ProvisionSet),
        );
    }
}

type LocateRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static mut Candidates,
        Option<&'static Probe>,
    ),
    Attaching,
>;

fn probe(
    mut requests: LocateRequests,
    wake: Option<Res<JobWake>>,
    paths: Res<NativePaths>,
    mut commands: Commands,
) {
    for (entity, phase, state, mut candidates, result) in &mut requests {
        if *phase != Phase::Locating
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if let Some(result) = result {
            commands.entity(entity).remove::<Probe>();
            if let Ok(output) = &result.output
                && output.status.success()
            {
                tracing::info!(
                    "axe {} at {}",
                    String::from_utf8_lossy(&output.stdout).trim(),
                    result.path.display()
                );
                let mut command = Command::new(&paths.xcrun);
                command.args(["simctl", "list", "devices", "booted", "-j"]);
                let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                let task = NativeTask::spawn(
                    async move { Ok(Booted(command.output().map_err(|error| error.to_string()))) },
                    wake,
                );
                commands.entity(entity).insert((
                    AttemptAxe {
                        path: result.path.clone(),
                    },
                    Phase::Booted,
                    Busy,
                    task,
                ));
                continue;
            }
        }
        let Some(path) = candidates.0.pop_front() else {
            commands.entity(entity).insert(Failure(format!(
                "`{}` not found; install it with `brew install cameroncooke/axe/axe`",
                Axe::BIN
            )));
            continue;
        };
        let mut command = Command::new(&path);
        command.arg("--version");
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                Ok(Probe {
                    path,
                    output: command.output().map_err(|error| error.to_string()),
                })
            },
            wake,
        );
        commands.entity(entity).insert((Busy, task));
    }
}

type SelectionRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttachedRoute,
        Option<&'static Booted>,
        Option<&'static Available>,
    ),
    Attaching,
>;

fn materialize(requests: SelectionRequests, mut commands: Commands) {
    for (entity, phase, state, _, booted, available) in &requests {
        if !matches!(phase, Phase::Booted | Phase::Available)
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        let result = match phase {
            Phase::Booted => {
                let Some(result) = booted else {
                    continue;
                };
                &result.0
            }
            Phase::Available => {
                let Some(result) = available else {
                    continue;
                };
                &result.0
            }
            _ => unreachable!(),
        };
        commands.entity(entity).remove::<(Booted, Available)>();
        let output = match result {
            Ok(output) if output.status.success() => Some(output),
            Ok(output) if *phase == Phase::Available => {
                commands.entity(entity).insert(Failure(format!(
                    "simctl could not list available devices: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )));
                continue;
            }
            Err(error) if *phase == Phase::Available => {
                commands
                    .entity(entity)
                    .insert(Failure(format!("could not run simctl: {error}")));
                continue;
            }
            _ => None,
        };
        let parsed = output
            .and_then(|output| serde_json::from_slice::<serde_json::Value>(&output.stdout).ok());
        let runtimes = parsed
            .as_ref()
            .and_then(|parsed| parsed.get("devices"))
            .and_then(|devices| devices.as_object());
        let mut order = 0;
        if let Some(runtimes) = runtimes {
            for (runtime, entries) in runtimes {
                let Some(version) = IosVersion::from_runtime_key(runtime) else {
                    continue;
                };
                let Some(entries) = entries.as_array() else {
                    continue;
                };
                for entry in entries {
                    let udid = entry.get("udid").and_then(|value| value.as_str());
                    let name = entry.get("name").and_then(|value| value.as_str());
                    let (Some(udid), Some(name)) = (udid, name) else {
                        continue;
                    };
                    let available =
                        entry.get("isAvailable").and_then(|value| value.as_bool()) != Some(false);
                    commands.spawn((
                        AttemptDevice {
                            udid: udid.to_string(),
                            name: name.to_string(),
                            version: Some(version.clone()),
                        },
                        Reported(available),
                        Order(order),
                        ChildOf(entity),
                    ));
                    order += 1;
                }
            }
        }
        commands.entity(entity).insert(Selecting);
    }
}

type SelectingRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttachedRoute,
    ),
    (
        With<Attempt>,
        With<Selecting>,
        Without<Busy>,
        Without<Failure>,
    ),
>;

fn select(
    requests: SelectingRequests,
    candidates: Query<(Entity, &AttemptDevice, &Reported, &Order, &ChildOf)>,
    paths: Res<NativePaths>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, phase, state, route) in &requests {
        if !matches!(phase, Phase::Booted | Phase::Available)
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        let mut selected: Option<(&AttemptDevice, u32)> = None;
        for (candidate, device, reported, order, parent) in &candidates {
            if parent.parent() != entity {
                continue;
            }
            commands.entity(candidate).despawn();
            let candidate_device = SimulatorDevice::from(device);
            let matches_route = route.0.version().is_none_or(|version| {
                candidate_device.version.as_ref() == Some(version)
                    && route
                        .0
                        .device_name()
                        .is_none_or(|name| name == candidate_device.name)
            });
            if !reported.0 || !matches_route {
                continue;
            }
            let replace = match selected {
                Some((current, previous)) => {
                    device.version > current.version
                        || (device.version == current.version && order.0 < previous)
                }
                None => true,
            };
            if replace {
                selected = Some((device, order.0));
            }
        }
        commands.entity(entity).remove::<Selecting>();
        let Some((device, _)) = selected else {
            if *phase == Phase::Booted {
                let mut command = Command::new(&paths.xcrun);
                command.args(["simctl", "list", "devices", "available", "-j"]);
                let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                let task = NativeTask::spawn(
                    async move {
                        Ok(Available(
                            command.output().map_err(|error| error.to_string()),
                        ))
                    },
                    wake,
                );
                commands
                    .entity(entity)
                    .insert((Phase::Available, Busy, task));
            } else {
                let runtime = route
                    .0
                    .version()
                    .map(|version| format!(" for iOS {version}"))
                    .unwrap_or_default();
                let model = route
                    .0
                    .device_name()
                    .map(|name| format!(" named {name}"))
                    .unwrap_or_default();
                commands.entity(entity).insert(Failure(format!(
                    "no available iOS Simulator{model}{runtime}"
                )));
            }
            continue;
        };
        if *phase == Phase::Booted {
            commands
                .entity(entity)
                .insert((device.clone(), Phase::Points));
            continue;
        }
        tracing::info!("booting {} ({})", device.name, device.udid);
        let mut command = Command::new(&paths.xcrun);
        command.args(["simctl", "boot", &device.udid]);
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move { Ok(Boot(command.output().map_err(|error| error.to_string()))) },
            wake,
        );
        commands
            .entity(entity)
            .insert((device.clone(), Phase::Booting, Busy, task));
    }
}

fn boot(
    requests: Query<(Entity, &Phase, &OperationState, &AttemptDevice, &Boot), Attaching>,
    paths: Res<NativePaths>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, phase, state, device, result) in &requests {
        if *phase != Phase::Booting
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if let Err(error) = &result.0 {
            commands
                .entity(entity)
                .insert(Failure(format!("could not run simctl boot: {error}")));
            continue;
        }
        let mut command = Command::new(&paths.xcrun);
        command.args(["simctl", "bootstatus", &device.udid, "-b"]);
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                Ok(BootReady(
                    command.output().map_err(|error| error.to_string()),
                ))
            },
            wake,
        );
        commands
            .entity(entity)
            .insert((Phase::BootReady, Busy, task));
    }
}

fn wait_boot(
    requests: Query<
        (
            Entity,
            &Phase,
            &OperationState,
            &AttemptDevice,
            &Boot,
            &BootReady,
        ),
        Attaching,
    >,
    mut commands: Commands,
) {
    for (entity, phase, state, device, boot, result) in &requests {
        if *phase != Phase::BootReady
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        match &result.0 {
            Ok(output) if output.status.success() => {
                tracing::info!("booted {} ({})", device.name, device.udid);
                commands
                    .entity(entity)
                    .remove::<(Boot, BootReady)>()
                    .insert(Phase::Points);
            }
            Ok(output) => {
                let boot_error = boot
                    .0
                    .as_ref()
                    .map(|output| String::from_utf8_lossy(&output.stderr).trim().to_string())
                    .unwrap_or_default();
                commands.entity(entity).insert(Failure(format!(
                    "could not boot {}: {} {}",
                    device.name,
                    boot_error,
                    String::from_utf8_lossy(&output.stderr).trim()
                )));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failure(format!("could not run simctl bootstatus: {error}")));
            }
        }
    }
}
