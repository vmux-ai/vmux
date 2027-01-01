use std::ffi::{OsStr, OsString};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, OperationState, Order};

use super::{
    Bytes, CargoVersionSlot, Directory, DirectoryReads, ForDirectory, HashesSlot, Input, KeySlot,
    Listed, MarkerSlot, Original, OutputFilter, OutputRow, OutputText, Phase, RequestFilter,
    RequestRow, Run, RustcVersionSlot, Scanned, Slot, Step,
};
use crate::Settings;
use crate::debug::jobs::{
    CaptureOutput, CreateDirectory, DirectoryEntries, HashInput, InspectPath, PathMetadata,
    ReadDirectory, RemoveDirectory, RenamePath, WriteFile,
};
use crate::debug::{Complete, Facts, Failed, Io, IoRequest};
use crate::environment::EnvVar;
use crate::execution::Failure;

pub(super) struct SeedPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SeedPhase {
    Inspect,
    Apply,
}

impl bevy_app::Plugin for SeedPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (SeedPhase::Inspect, SeedPhase::Apply)
                .chain()
                .in_set(Step::Seed),
        )
        .add_systems(
            Update,
            (scan, versions, hashes, key)
                .chain()
                .in_set(SeedPhase::Inspect),
        )
        .add_systems(
            Update,
            (inspect, record, finish, restore)
                .chain()
                .in_set(SeedPhase::Apply),
        );
    }
}

fn scan(
    mut requests: Query<RequestRow, RequestFilter>,
    directories: Query<
        (Entity, &Cwd, &ChildOf, Has<Listed>, Option<&DirectoryReads>),
        (With<Directory>, Without<Scanned>),
    >,
    readbacks: Query<(&DirectoryEntries, &ForDirectory, &OperationState), With<Slot>>,
    facts: Facts,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Scan || facts.pending(row.entity) {
            continue;
        }
        let mut remaining = false;
        let mut previous = None;
        for (directory, path, parent, listed, receipts) in &directories {
            if parent.parent() != row.entity {
                continue;
            }
            remaining = true;
            if !listed {
                previous = Some(
                    commands
                        .spawn(IoRequest::from((
                            &mut *row.sequence,
                            row.entity,
                            previous,
                            ReadDirectory(path.0.clone()),
                            (Slot, ForDirectory(directory)),
                        )))
                        .id(),
                );
                commands.entity(directory).insert(Listed);
                wake.0.wake_by_ref();
                continue;
            }
            let Some(receipts) = receipts else {
                continue;
            };
            let mut entries = None;
            for receipt in receipts.iter() {
                let Ok((data, owner, state)) = readbacks.get(receipt) else {
                    continue;
                };
                if owner.0 == directory && *state == OperationState::Succeeded {
                    entries = Some(&data.0);
                    break;
                }
            }
            let Some(entries) = entries else {
                continue;
            };
            for (path, metadata) in entries {
                if matches!(
                    path.file_name().and_then(|name| name.to_str()),
                    Some(".git" | ".worktrees" | ".vmux" | ".build-tools" | "target")
                ) {
                    continue;
                }
                if metadata.is_dir() {
                    commands.spawn((
                        Name::new(path.display().to_string()),
                        Cwd(path.clone()),
                        Directory,
                        ChildOf(row.entity),
                    ));
                } else if metadata.is_file()
                    && (matches!(
                        path.file_name().and_then(|name| name.to_str()),
                        Some(
                            "Cargo.toml" | "Cargo.lock" | "rust-toolchain" | "rust-toolchain.toml"
                        )
                    ) || path
                        .parent()
                        .is_some_and(|parent| parent.file_name() == Some(OsStr::new(".cargo")))
                        && matches!(
                            path.file_name().and_then(|name| name.to_str()),
                            Some("config" | "config.toml")
                        ))
                {
                    commands.spawn((
                        Name::new(path.display().to_string()),
                        Cwd(path.clone()),
                        Input,
                        ChildOf(row.entity),
                    ));
                }
            }
            commands.entity(directory).insert(Scanned);
            wake.0.wake_by_ref();
        }
        if !remaining {
            *row.phase = Phase::Versions;
            wake.0.wake_by_ref();
        }
    }
}

fn versions(
    mut requests: Query<RequestRow, RequestFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Versions {
            continue;
        }
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *row.sequence,
                    row.entity,
                    None,
                    CaptureOutput::from((
                        &row.settings.0,
                        &row.checkout.root,
                        EnvVar::from((&row.settings.0, "CARGO_BIN"))
                            .0
                            .unwrap_or(OsStr::new("cargo"))
                            .to_owned(),
                        vec!["-V".into()],
                    )),
                    (Slot, CargoVersionSlot),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            previous,
            CaptureOutput::from((
                &row.settings.0,
                &row.checkout.root,
                EnvVar::from((&row.settings.0, "RUSTC"))
                    .0
                    .unwrap_or(OsStr::new("rustc"))
                    .to_owned(),
                vec!["-vV".into()],
            )),
            (Slot, RustcVersionSlot),
        )));
        *row.phase = Phase::Hashes;
        wake.0.wake_by_ref();
    }
}

fn hashes(
    mut requests: Query<RequestRow, RequestFilter>,
    files: Query<(&Cwd, &ChildOf), With<Input>>,
    facts: Facts,
    outputs: Query<OutputRow, OutputFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Hashes || facts.pending(row.entity) {
            continue;
        }
        let Some(cargo) = OutputText::<CargoVersionSlot>::from((&outputs, row.entity)).0 else {
            continue;
        };
        let Some(rustc) = OutputText::<RustcVersionSlot>::from((&outputs, row.entity)).0 else {
            continue;
        };
        let mut bytes = format!("cargo={}\nrustc={}\n", cargo.trim_end(), rustc.trim_end());
        if EnvVar::from((&row.settings.0, "VMUX_DX_PLATFORM")).0 == Some(OsStr::new("web")) {
            bytes.push_str("vmux-dx-platform=web\n");
        }
        for (label, name) in [
            ("rustc-wrapper", "RUSTC_WRAPPER"),
            ("rustc-workspace-wrapper", "RUSTC_WORKSPACE_WRAPPER"),
            ("cargo-incremental", "CARGO_INCREMENTAL"),
            ("rustflags", "RUSTFLAGS"),
            ("cargo-encoded-rustflags", "CARGO_ENCODED_RUSTFLAGS"),
            ("cargo-build-target", "CARGO_BUILD_TARGET"),
            ("macosx-deployment-target", "MACOSX_DEPLOYMENT_TARGET"),
        ] {
            bytes.push_str(&format!(
                "{label}={}\n",
                EnvVar::from((&row.settings.0, name))
                    .0
                    .unwrap_or(OsStr::new(""))
                    .to_string_lossy()
            ));
        }
        let mut paths = Vec::new();
        for (path, parent) in &files {
            if parent.parent() == row.entity {
                paths.push(path.0.clone());
            }
        }
        paths.sort();
        let mut arguments = vec![OsString::from("hash-object")];
        for path in paths {
            let relative = path
                .strip_prefix(&row.checkout.root)
                .expect("scanned checkout input");
            bytes.push_str(&format!("file={}\n", relative.display()));
            arguments.push(path.into_os_string());
        }
        if arguments.len() == 1 {
            commands.spawn(IoRequest::from((
                &mut *row.sequence,
                row.entity,
                None,
                HashInput {
                    environment: row.settings.0.clone(),
                    cwd: row.checkout.root.clone(),
                    bytes: bytes.into_bytes(),
                },
                (Slot, KeySlot),
            )));
            *row.phase = Phase::Inspect;
        } else {
            commands
                .entity(row.entity)
                .insert(Bytes(bytes.into_bytes()));
            commands.spawn(IoRequest::from((
                &mut *row.sequence,
                row.entity,
                None,
                CaptureOutput::from((&row.settings.0, &row.checkout.root, "git".into(), arguments)),
                (Slot, HashesSlot),
            )));
            *row.phase = Phase::Key;
        }
        wake.0.wake_by_ref();
    }
}

fn key(
    mut requests: Query<RequestRow, RequestFilter>,
    inputs: Query<&Bytes>,
    facts: Facts,
    outputs: Query<OutputRow, OutputFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Key || facts.pending(row.entity) {
            continue;
        }
        let Some(hashes) = OutputText::<HashesSlot>::from((&outputs, row.entity)).0 else {
            continue;
        };
        let Ok(input) = inputs.get(row.entity) else {
            continue;
        };
        let mut bytes = input.0.clone();
        bytes.extend_from_slice(hashes.as_bytes());
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            None,
            HashInput {
                environment: row.settings.0.clone(),
                cwd: row.checkout.root.clone(),
                bytes,
            },
            (Slot, KeySlot),
        )));
        *row.phase = Phase::Inspect;
        wake.0.wake_by_ref();
    }
}

fn inspect(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    outputs: Query<OutputRow, OutputFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Inspect || facts.pending(row.entity) {
            continue;
        }
        let Some(key) = OutputText::<KeySlot>::from((&outputs, row.entity)).0 else {
            continue;
        };
        let key = key.trim();
        if !matches!(key.len(), 40 | 64) || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            commands
                .entity(row.entity)
                .insert(Failed(Failure::from("Git returned an invalid seed key")));
            continue;
        }
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            None,
            InspectPath(row.checkout.target.join(".vmux-seed")),
            (Slot, MarkerSlot),
        )));
        *row.phase = Phase::Record;
        wake.0.wake_by_ref();
    }
}

fn record(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    markers: Query<
        (&PathMetadata, &Order, &ChildOf, &OperationState),
        (With<Io>, With<Slot>, With<MarkerSlot>),
    >,
    outputs: Query<OutputRow, OutputFilter>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Record || facts.pending(row.entity) {
            continue;
        }
        let Some(PathMetadata(metadata)) = markers
            .iter()
            .filter(|(_, _, parent, state)| {
                parent.parent() == row.entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, order, _, _)| order.0)
            .map(|(metadata, _, _, _)| metadata)
        else {
            continue;
        };
        if metadata.as_ref().is_some_and(|metadata| !metadata.is_dir()) {
            commands
                .entity(row.entity)
                .insert(Failed(Failure::from("Seed marker must be a directory")));
            continue;
        }
        let Some(key) = OutputText::<KeySlot>::from((&outputs, row.entity)).0 else {
            continue;
        };
        let marker = row.checkout.target.join(".vmux-seed");
        let staging = marker.join(format!(".pending-{}", row.entity.to_bits()));
        let mut previous = None;
        if metadata.is_some() {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *row.sequence,
                        row.entity,
                        previous,
                        RemoveDirectory(marker.clone()),
                        (),
                    )))
                    .id(),
            );
        }
        previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *row.sequence,
                    row.entity,
                    previous,
                    CreateDirectory(marker.clone()),
                    (),
                )))
                .id(),
        );
        previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *row.sequence,
                    row.entity,
                    previous,
                    WriteFile(staging.clone(), Vec::new()),
                    (),
                )))
                .id(),
        );
        commands.spawn(IoRequest::from((
            &mut *row.sequence,
            row.entity,
            previous,
            RenamePath(staging, marker.join(key.trim())),
            (),
        )));
        *row.phase = Phase::Done;
        wake.0.wake_by_ref();
    }
}

fn finish(mut requests: Query<RequestRow, RequestFilter>, facts: Facts, mut commands: Commands) {
    for row in &mut requests {
        if *row.phase == Phase::Done && !facts.pending(row.entity) {
            commands.entity(row.entity).insert(Complete);
        }
    }
}

fn restore(
    mut requests: Query<
        (Entity, &Original, &mut Settings),
        (With<Run>, Or<(With<Complete>, With<Failed>)>),
    >,
    mut commands: Commands,
) {
    for (entity, original, mut settings) in &mut requests {
        match &original.0 {
            Some(value) => {
                settings
                    .0
                    .values
                    .insert("CARGO_INCREMENTAL".into(), value.clone());
            }
            None => {
                settings.0.values.remove(OsStr::new("CARGO_INCREMENTAL"));
            }
        }
        commands.entity(entity).remove::<Original>();
    }
}
