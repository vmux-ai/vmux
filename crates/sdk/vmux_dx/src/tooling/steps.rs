use std::ffi::{OsStr, OsString};
use std::time::Instant;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationBundle, OperationState};

use super::{
    AdvanceRequestFilter, AdvanceRequestRow, AdvanceResultRow, Bootstrap, Compiling, Complete,
    DecideStep, Failed, Guard, Io, Owner, Phase, Received,
};
use crate::debug::jobs::{Flight, FlightPending};
use crate::environment::{EnvPresent, EnvVar};
use crate::execution::Failure;
use crate::storage_runtime::jobs::{Capture, Inspect};
use crate::tooling::jobs::{Acquire, CreateDirectory, Handoff, Lock, SourceKey};

pub(super) struct StepsPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AdvancePhase {
    Observe,
    Build,
}

impl bevy_app::Plugin for StepsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (AdvancePhase::Observe, AdvancePhase::Build)
                .chain()
                .in_set(DecideStep::Advance),
        )
        .add_systems(
            Update,
            (observe_input, observe_compiler, prepare_input)
                .chain()
                .in_set(AdvancePhase::Observe),
        )
        .add_systems(
            Update,
            (check, compile, handoff)
                .chain()
                .in_set(AdvancePhase::Build),
        );
    }
}

fn observe_input(
    mut requests: Query<AdvanceRequestRow, AdvanceRequestFilter>,
    blocking: Query<&Owner, Or<((With<Io>, Without<Received>), With<Guard>)>>,
    results: Query<AdvanceResultRow, With<Received>>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        let entity = row.entity;
        if blocking.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        let mut _settled = false;
        for result in &results {
            if result.owner.0 != entity {
                continue;
            }
            match *row.phase {
                Phase::Manifest => {
                    if result.metadata.is_some_and(|value| {
                        value.0.as_ref().is_some_and(|metadata| metadata.is_file())
                    }) {
                        *row.phase = Phase::Source;
                    } else {
                        commands.entity(entity).insert(Complete);
                        _settled = true;
                    }
                }
                Phase::Source => {
                    let Some(fingerprint) = result.fingerprint else {
                        continue;
                    };
                    if fingerprint.0 == env!("VMUX_DX_SOURCE_KEY") {
                        commands.entity(entity).insert(Complete);
                        _settled = true;
                    } else if EnvPresent::from((&row.settings.0, "VMUX_DX_HANDOFF")).0 {
                        commands.entity(entity).insert(Failed(Failure::from("The refreshed CLI still differs from its checkout; compiler inputs changed during bootstrap")));
                        _settled = true;
                    } else {
                        *row.phase = Phase::Cache;
                    }
                }
                Phase::Cache => {
                    let Some(metadata) = result.metadata else {
                        continue;
                    };
                    if metadata
                        .0
                        .as_ref()
                        .is_some_and(|metadata| metadata.is_symlink())
                    {
                        commands.entity(entity).insert(Failed(Failure::from(
                            "Development tool cache must not be a symlink",
                        )));
                        _settled = true;
                    } else {
                        *row.phase = Phase::Create;
                    }
                }
                Phase::Create if result.done.is_some() => *row.phase = Phase::Guard,
                _ => continue,
            }

            commands.entity(result.entity).despawn();
        }
    }
}

fn observe_compiler(
    mut requests: Query<AdvanceRequestRow, AdvanceRequestFilter>,
    blocking: Query<&Owner, Or<((With<Io>, Without<Received>), With<Guard>)>>,
    results: Query<AdvanceResultRow, With<Received>>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        let entity = row.entity;
        if blocking.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        let mut _settled = false;
        for result in &results {
            if result.owner.0 != entity {
                continue;
            }
            match *row.phase {
                Phase::Acquire => {
                    let Some(lock) = result.lock else {
                        continue;
                    };
                    commands.entity(entity).insert(lock.clone());
                    *row.phase = Phase::Recheck;
                }
                Phase::Compile => {
                    let Some(output) = result.output else {
                        continue;
                    };
                    if output.0.status.success() {
                        *row.phase = Phase::Binary;
                    } else {
                        let mut error = Failure::from(output.0.status);
                        if !output.0.stderr.is_empty() {
                            error = Failure::from((
                                error,
                                String::from_utf8_lossy(&output.0.stderr).trim(),
                            ));
                        }
                        commands.entity(entity).insert(Failed(error));
                        _settled = true;
                    }
                }
                Phase::Binary => {
                    if result.metadata.is_some_and(|value| {
                        value.0.as_ref().is_some_and(|metadata| metadata.is_file())
                    }) {
                        *row.phase = Phase::Release;
                    } else {
                        commands.entity(entity).insert(Failed(Failure::from(
                            "Development CLI build produced no executable",
                        )));
                        _settled = true;
                    }
                }
                _ => continue,
            }

            commands.entity(result.entity).despawn();
        }
    }
}

fn prepare_input(
    mut requests: Query<AdvanceRequestRow, AdvanceRequestFilter>,
    blocking: Query<&Owner, Or<((With<Io>, Without<Received>), With<Guard>)>>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, checkout) = (row.entity, row.checkout);
        if blocking.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        match *row.phase {
            Phase::Source => {
                commands.spawn((
                    Io,
                    Owner(entity),
                    SourceKey(checkout.root.clone()),
                    OperationBundle::named("dx.bootstrap.io"),
                    ChildOf(entity),
                ));
            }
            Phase::Cache => {
                let Some(parent) = checkout.target.parent() else {
                    commands.entity(entity).insert(Failed(Failure::from(
                        "Development tool cache path has no parent directory",
                    )));
                    continue;
                };
                commands.spawn((
                    Io,
                    Owner(entity),
                    Inspect(parent.to_path_buf()),
                    OperationBundle::named("dx.bootstrap.io"),
                    ChildOf(entity),
                ));
            }
            Phase::Create => {
                let Some(parent) = checkout.target.parent() else {
                    commands.entity(entity).insert(Failed(Failure::from(
                        "Development tool cache path has no parent directory",
                    )));
                    continue;
                };
                commands.spawn((
                    Io,
                    Owner(entity),
                    CreateDirectory(parent.to_path_buf()),
                    OperationBundle::named("dx.bootstrap.io"),
                    ChildOf(entity),
                ));
            }
            Phase::Acquire => {
                commands.spawn((
                    Io,
                    Owner(entity),
                    Acquire {
                        root: checkout.root.clone(),
                        target: checkout.target.clone(),
                    },
                    OperationBundle::named("dx.bootstrap.io"),
                    ChildOf(entity),
                ));
            }
            _ => continue,
        }
    }
}

fn check(
    mut requests: Query<AdvanceRequestRow, AdvanceRequestFilter>,
    blocking: Query<&Owner, Or<((With<Io>, Without<Received>), With<Guard>)>>,
    loans: Query<&Lock, With<Bootstrap>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let entity = row.entity;
        if blocking.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        match *row.phase {
            Phase::Guard | Phase::Recheck => {
                let loan = loans.get(entity).ok().map(|lock| lock.0.clone());
                commands.spawn((
                    Guard,
                    Owner(entity),
                    ChildOf(entity),
                    crate::Attempt(1),
                    crate::Running,
                    crate::Started {
                        context: entity,
                        attempt: 1,
                    },
                    OperationState::Running,
                    crate::storage_runtime::Spec::from(crate::storage_runtime::RequestKind::Guard),
                    crate::storage_runtime::Captured {
                        root: entity,
                        attempt: 1,
                    },
                    crate::storage_runtime::Loan(loan),
                ));
                wake.0.wake_by_ref();
            }
            _ => continue,
        }
    }
}

fn compile(
    mut requests: Query<AdvanceRequestRow, AdvanceRequestFilter>,
    blocking: Query<&Owner, Or<((With<Io>, Without<Received>), With<Guard>)>>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, checkout, settings) = (row.entity, row.checkout, row.settings);
        if blocking.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        match *row.phase {
            Phase::Compile => {
                let mut environment = settings.0.clone();
                for key in ["CARGO_BUILD_TARGET", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"] {
                    environment.values.remove(OsStr::new(key));
                }
                let program = EnvVar::from((&environment, "CARGO_BIN"))
                    .0
                    .unwrap_or(OsStr::new("cargo"))
                    .to_owned();
                let config = crate::project_config::DxProjectConfig::try_from(&checkout.root)
                    .unwrap_or_default();
                let cli_package = config
                    .workspace
                    .cli_package
                    .as_deref()
                    .or_else(|| config.targets.cli.as_ref().map(|cli| cli.package.as_str()))
                    .unwrap_or("cli");
                let bootstrap_features = config
                    .targets
                    .cli
                    .as_ref()
                    .and_then(|cli| cli.bootstrap_features.as_deref())
                    .unwrap_or("dx");
                let mut argv: Vec<OsString> = vec![
                    "build".into(),
                    "--locked".into(),
                    "-p".into(),
                    cli_package.into(),
                    "--no-default-features".into(),
                    "--features".into(),
                    bootstrap_features.into(),
                    "--target-dir".into(),
                    checkout.target.clone().into_os_string(),
                ];
                let _ = &mut argv;
                commands.entity(entity).insert(Compiling(Instant::now()));
                commands.spawn((
                    Io,
                    Owner(entity),
                    Capture {
                        environment,
                        directory: checkout.root.clone(),
                        program,
                        arguments: argv,
                    },
                    OperationBundle::named("dx.bootstrap.io"),
                    ChildOf(entity),
                ));
            }
            Phase::Binary => {
                commands.entity(entity).remove::<Compiling>();
                commands.spawn((
                    Io,
                    Owner(entity),
                    Inspect(checkout.target.join("debug/vmux")),
                    OperationBundle::named("dx.bootstrap.io"),
                    ChildOf(entity),
                ));
            }
            _ => continue,
        }
    }
}

fn handoff(
    mut requests: Query<AdvanceRequestRow, AdvanceRequestFilter>,
    blocking: Query<&Owner, Or<((With<Io>, Without<Received>), With<Guard>)>>,
    flights: Query<(&Owner, &Flight)>,
    headers: Query<(), With<crate::tui::HeaderShown>>,
    mut tui: Query<(&mut crate::tui::Hud, &mut crate::tui::TerminalSession)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        let (entity, checkout, arguments) = (row.entity, row.checkout, row.arguments);
        if blocking.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        match *row.phase {
            Phase::Release => {
                if flights
                    .iter()
                    .any(|(owner, flight)| owner.0 == entity && FlightPending::from(flight).0)
                {
                    continue;
                }
                commands.entity(entity).remove::<Lock>();
                *row.phase = Phase::Handoff;
                wake.0.wake_by_ref();
            }
            Phase::Handoff => {
                let mut expanded = false;
                if let Some((mut hud, mut terminal)) = tui.iter_mut().next() {
                    expanded = hud.expanded;
                    if hud.live_session_active {
                        *terminal = crate::tui::TerminalSession::default();
                        hud.live_session_active = false;
                    }
                }
                commands.spawn((
                    Io,
                    Owner(entity),
                    Handoff {
                        binary: checkout.target.join("debug/vmux"),
                        arguments: arguments.0.clone(),
                        header_shown: !headers.is_empty(),
                        expanded,
                    },
                    OperationBundle::named("dx.bootstrap.io"),
                    ChildOf(entity),
                ));
            }
            _ => continue,
        }
    }
}
