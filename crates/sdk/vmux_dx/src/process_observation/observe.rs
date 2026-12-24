use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, OperationBundle, Ready};

use super::{Failed, Opened, Owner, Phase, Pid, Read, Received, Request, Step, User};
use crate::Settings;
use crate::execution::Failure;
use crate::repository::Checkout;
use crate::storage_runtime::jobs::ToolOutput;

pub(super) struct ObservePlugin;

impl bevy_app::Plugin for ObservePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (parse, parse_opened, inspect).chain().in_set(Step::Observe),
        );
    }
}

fn parse(
    mut requests: Query<
        (Entity, &Request, &ChildOf, &mut Phase),
        (Without<Failed>, Without<Ready>),
    >,
    results: Query<(Entity, &Owner, &ToolOutput), With<Received>>,
    contexts: Query<(&Checkout, &Settings)>,
    mut commands: Commands,
) {
    for (entity, request, _, mut phase) in &mut requests {
        let Ok((_checkout, _settings)) = contexts.get(request.context) else {
            continue;
        };
        let mut _received = false;
        for (receipt, owner, output) in &results {
            if owner.0 != entity {
                continue;
            }
            _received = true;
            let valid = if *phase == Phase::Opened {
                matches!(output.0.status.code(), Some(0 | 1))
            } else {
                output.0.status.success()
            };
            if !valid {
                let mut error = Failure::status(output.0.status);
                if !output.0.stderr.is_empty() {
                    error = error.context(String::from_utf8_lossy(&output.0.stderr).trim());
                }
                commands.entity(entity).insert(Failed(error));
                commands.entity(receipt).despawn();
                continue;
            }
            let text = match std::str::from_utf8(&output.0.stdout) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    commands.entity(receipt).despawn();
                    continue;
                }
            };
            match *phase {
                Phase::Processes => {
                    for line in text.lines() {
                        let Some((pid, command)) = line.trim().split_once(char::is_whitespace)
                        else {
                            continue;
                        };
                        let pid = match pid.parse::<u32>() {
                            Ok(pid) => pid,
                            Err(error) => {
                                commands
                                    .entity(entity)
                                    .insert(Failed(Failure::message(error.to_string())));
                                break;
                            }
                        };
                        if pid != std::process::id() {
                            commands.spawn((
                                Pid(pid),
                                Name::new(command.trim().to_owned()),
                                Owner(entity),
                                ChildOf(entity),
                            ));
                        }
                    }
                    *phase = Phase::User;
                }
                Phase::User => {
                    let uid = text.trim();
                    if uid.is_empty() || !uid.bytes().all(|byte| byte.is_ascii_digit()) {
                        commands.entity(entity).insert(Failed(Failure::message(
                            "Cannot determine the current user",
                        )));
                    } else {
                        commands.entity(entity).insert(User(uid.to_owned()));
                        *phase = Phase::Opened;
                    }
                }
                _ => continue,
            }

            commands.entity(receipt).despawn();
        }
    }
}

fn parse_opened(
    mut requests: Query<
        (Entity, &Request, &ChildOf, &mut Phase),
        (Without<Failed>, Without<Ready>),
    >,
    results: Query<(Entity, &Owner, &ToolOutput), With<Received>>,
    existing: Query<(Entity, &Owner, &Pid)>,
    contexts: Query<(&Checkout, &Settings)>,
    mut commands: Commands,
) {
    for (entity, request, _, phase) in &mut requests {
        let Ok((_checkout, _settings)) = contexts.get(request.context) else {
            continue;
        };
        let mut _received = false;
        for (receipt, owner, output) in &results {
            if owner.0 != entity {
                continue;
            }
            _received = true;
            let valid = if *phase == Phase::Opened {
                matches!(output.0.status.code(), Some(0 | 1))
            } else {
                output.0.status.success()
            };
            if !valid {
                let mut error = Failure::status(output.0.status);
                if !output.0.stderr.is_empty() {
                    error = error.context(String::from_utf8_lossy(&output.0.stderr).trim());
                }
                commands.entity(entity).insert(Failed(error));
                commands.entity(receipt).despawn();
                continue;
            }
            let text = match std::str::from_utf8(&output.0.stdout) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    commands.entity(receipt).despawn();
                    continue;
                }
            };
            match *phase {
                Phase::Opened => {
                    let mut by_pid = std::collections::HashMap::new();
                    for (candidate, owner, value) in &existing {
                        if owner.0 == entity {
                            by_pid.insert(value.0, candidate);
                        }
                    }
                    let mut process = None;
                    let mut count = 0;
                    for line in text.lines() {
                        if let Some(value) = line.strip_prefix('p') {
                            process = None;
                            let pid = match value.parse::<u32>() {
                                Ok(pid) => pid,
                                Err(error) => {
                                    commands
                                        .entity(entity)
                                        .insert(Failed(Failure::message(error.to_string())));
                                    break;
                                }
                            };
                            if pid == std::process::id() {
                                continue;
                            }
                            let spawned = *by_pid.entry(pid).or_insert_with(|| {
                                commands
                                    .spawn((
                                        Pid(pid),
                                        Name::new("Opened artifact owner"),
                                        Owner(entity),
                                        ChildOf(entity),
                                    ))
                                    .id()
                            });
                            process = Some(spawned);
                        } else if let Some(path) = line.strip_prefix('n')
                            && let Some(process) = process
                        {
                            count += 1;
                            commands.spawn((
                                Opened,
                                Cwd(PathBuf::from(path)),
                                Owner(entity),
                                ChildOf(process),
                            ));
                        }
                    }
                    if count == 0 {
                        commands.entity(entity).insert(Failed(Failure::message(
                            "Cannot inspect running artifacts: lsof returned no open paths",
                        )));
                    } else {
                        commands.entity(entity).insert(Ready);
                    }
                }
                _ => continue,
            }

            commands.entity(receipt).despawn();
        }
    }
}

fn inspect(
    mut requests: Query<
        (Entity, &Request, &ChildOf, &mut Phase),
        (Without<Failed>, Without<Ready>),
    >,
    contexts: Query<(&Checkout, &Settings)>,
    users: Query<&User>,
    pending: Query<&Owner, With<Read>>,
    mut commands: Commands,
) {
    for (entity, request, _, phase) in &mut requests {
        let Ok((checkout, settings)) = contexts.get(request.context) else {
            continue;
        };

        if pending.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        let (program, arguments) = match *phase {
            Phase::Processes => ("ps", vec!["-axo".into(), "pid=,args=".into()]),
            Phase::User => ("id", vec!["-u".into()]),
            Phase::Opened => {
                let Ok(user) = users.get(entity) else {
                    continue;
                };
                (
                    "lsof",
                    vec![
                        "-w".into(),
                        "-n".into(),
                        "-P".into(),
                        "-a".into(),
                        "-u".into(),
                        user.0.clone().into(),
                        "-d".into(),
                        "txt,cwd".into(),
                        "-Fpn".into(),
                    ],
                )
            }
        };
        commands.spawn((
            Owner(entity),
            ChildOf(entity),
            OperationBundle::named("dx.processes.io"),
            Read {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: program.into(),
                arguments,
            },
        ));
    }
}
