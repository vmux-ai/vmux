use std::ffi::{OsStr, OsString};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, OperationState, Order};

use super::{
    Bytes, CargoVersionSlot, Directory, DirectoryReads, ForDirectory, HashesSlot, Input, KeySlot,
    Listed, MarkerSlot, Original, OutputText, Outputs, Phase, Requests, Run, RustcVersionSlot,
    Scanned, Slot, Step,
};
use crate::Settings;
use crate::debug::jobs::{
    CaptureOutput, CreateDirectory, DirectoryEntries, HashInput, InspectPath, PathMetadata,
    ReadDirectory, RemoveDirectory, RenamePath, WriteFile,
};
use crate::debug::{Complete, Facts, Failed, Io, IoWriter};
use crate::execution::Failure;

pub(super) struct SeedPlugin;

impl bevy_app::Plugin for SeedPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                scan, versions, hashes, key, inspect, record, finish, restore,
            )
                .chain()
                .in_set(Step::Seed),
        );
    }
}

type Directories<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Cwd,
        &'static ChildOf,
        Has<Listed>,
        Option<&'static DirectoryReads>,
    ),
    (With<Directory>, Without<Scanned>),
>;

type Readbacks<'w, 's> = Query<
    'w,
    's,
    (
        &'static DirectoryEntries,
        &'static ForDirectory,
        &'static OperationState,
    ),
    With<Slot>,
>;

fn scan(
    mut requests: Requests,
    directories: Directories,
    readbacks: Readbacks,
    facts: Facts,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, _, _, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Scan || facts.pending(entity) {
            continue;
        }
        let mut remaining = false;
        let mut previous = None;
        for (directory, path, parent, listed, receipts) in &directories {
            if parent.parent() != entity {
                continue;
            }
            remaining = true;
            if !listed {
                io.request(
                    &mut sequence,
                    entity,
                    &mut previous,
                    ReadDirectory(path.0.clone()),
                    (Slot, ForDirectory(directory)),
                    false,
                );
                io.commands.entity(directory).insert(Listed);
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
                    io.commands.spawn((
                        Name::new(path.display().to_string()),
                        Cwd(path.clone()),
                        Directory,
                        ChildOf(entity),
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
                    io.commands.spawn((
                        Name::new(path.display().to_string()),
                        Cwd(path.clone()),
                        Input,
                        ChildOf(entity),
                    ));
                }
            }
            io.commands.entity(directory).insert(Scanned);
            wake.0.wake_by_ref();
        }
        if !remaining {
            *phase = Phase::Versions;
            wake.0.wake_by_ref();
        }
    }
}

fn versions(mut requests: Requests, mut io: IoWriter, wake: Res<JobWake>) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Versions {
            continue;
        }
        let mut previous = None;
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("CARGO_BIN")
                    .unwrap_or(OsStr::new("cargo"))
                    .to_owned(),
                vec!["-V".into()],
            ),
            (Slot, CargoVersionSlot),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CaptureOutput::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("RUSTC")
                    .unwrap_or(OsStr::new("rustc"))
                    .to_owned(),
                vec!["-vV".into()],
            ),
            (Slot, RustcVersionSlot),
            false,
        );
        *phase = Phase::Hashes;
        wake.0.wake_by_ref();
    }
}

fn hashes(
    mut requests: Requests,
    files: Query<(&Cwd, &ChildOf), With<Input>>,
    facts: Facts,
    outputs: Outputs,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Hashes || facts.pending(entity) {
            continue;
        }
        let Some(cargo) = OutputText::<CargoVersionSlot>::from((&outputs, entity)).0 else {
            continue;
        };
        let Some(rustc) = OutputText::<RustcVersionSlot>::from((&outputs, entity)).0 else {
            continue;
        };
        let mut bytes = format!("cargo={}\nrustc={}\n", cargo.trim_end(), rustc.trim_end());
        if settings.0.get("VMUX_DX_PLATFORM") == Some(OsStr::new("web")) {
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
                settings
                    .0
                    .get(name)
                    .unwrap_or(OsStr::new(""))
                    .to_string_lossy()
            ));
        }
        let mut paths = Vec::new();
        for (path, parent) in &files {
            if parent.parent() == entity {
                paths.push(path.0.clone());
            }
        }
        paths.sort();
        let mut arguments = vec![OsString::from("hash-object")];
        for path in paths {
            let relative = path
                .strip_prefix(&checkout.root)
                .expect("scanned checkout input");
            bytes.push_str(&format!("file={}\n", relative.display()));
            arguments.push(path.into_os_string());
        }
        if arguments.len() == 1 {
            io.request(
                &mut sequence,
                entity,
                &mut None,
                HashInput {
                    environment: settings.0.clone(),
                    cwd: checkout.root.clone(),
                    bytes: bytes.into_bytes(),
                },
                (Slot, KeySlot),
                false,
            );
            *phase = Phase::Inspect;
        } else {
            io.commands.entity(entity).insert(Bytes(bytes.into_bytes()));
            io.request(
                &mut sequence,
                entity,
                &mut None,
                CaptureOutput::new(&settings.0, &checkout.root, "git".into(), arguments),
                (Slot, HashesSlot),
                false,
            );
            *phase = Phase::Key;
        }
        wake.0.wake_by_ref();
    }
}

fn key(
    mut requests: Requests,
    inputs: Query<&Bytes>,
    facts: Facts,
    outputs: Outputs,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Key || facts.pending(entity) {
            continue;
        }
        let Some(hashes) = OutputText::<HashesSlot>::from((&outputs, entity)).0 else {
            continue;
        };
        let Ok(input) = inputs.get(entity) else {
            continue;
        };
        let mut bytes = input.0.clone();
        bytes.extend_from_slice(hashes.as_bytes());
        io.request(
            &mut sequence,
            entity,
            &mut None,
            HashInput {
                environment: settings.0.clone(),
                cwd: checkout.root.clone(),
                bytes,
            },
            (Slot, KeySlot),
            false,
        );
        *phase = Phase::Inspect;
        wake.0.wake_by_ref();
    }
}

fn inspect(
    mut requests: Requests,
    facts: Facts,
    outputs: Outputs,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, _, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Inspect || facts.pending(entity) {
            continue;
        }
        let Some(key) = OutputText::<KeySlot>::from((&outputs, entity)).0 else {
            continue;
        };
        let key = key.trim();
        if !matches!(key.len(), 40 | 64) || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Git returned an invalid seed key")));
            continue;
        }
        io.request(
            &mut sequence,
            entity,
            &mut None,
            InspectPath(checkout.target.join(".vmux-seed")),
            (Slot, MarkerSlot),
            false,
        );
        *phase = Phase::Record;
        wake.0.wake_by_ref();
    }
}

type MarkerResults<'w, 's> = Query<
    'w,
    's,
    (
        &'static PathMetadata,
        &'static Order,
        &'static ChildOf,
        &'static OperationState,
    ),
    (With<Io>, With<Slot>, With<MarkerSlot>),
>;

fn record(
    mut requests: Requests,
    facts: Facts,
    markers: MarkerResults,
    outputs: Outputs,
    mut io: IoWriter,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, _, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Record || facts.pending(entity) {
            continue;
        }
        let Some(PathMetadata(metadata)) = markers
            .iter()
            .filter(|(_, _, parent, state)| {
                parent.parent() == entity && **state == OperationState::Succeeded
            })
            .max_by_key(|(_, order, _, _)| order.0)
            .map(|(metadata, _, _, _)| metadata)
        else {
            continue;
        };
        if metadata.as_ref().is_some_and(|metadata| !metadata.is_dir()) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message("Seed marker must be a directory")));
            continue;
        }
        let Some(key) = OutputText::<KeySlot>::from((&outputs, entity)).0 else {
            continue;
        };
        let marker = checkout.target.join(".vmux-seed");
        let staging = marker.join(format!(".pending-{}", entity.to_bits()));
        let mut previous = None;
        if metadata.is_some() {
            io.request(
                &mut sequence,
                entity,
                &mut previous,
                RemoveDirectory(marker.clone()),
                (),
                false,
            );
        }
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            CreateDirectory(marker.clone()),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            WriteFile(staging.clone(), Vec::new()),
            (),
            false,
        );
        io.request(
            &mut sequence,
            entity,
            &mut previous,
            RenamePath(staging, marker.join(key.trim())),
            (),
            false,
        );
        *phase = Phase::Done;
        wake.0.wake_by_ref();
    }
}

fn finish(mut requests: Requests, facts: Facts, mut io: IoWriter) {
    for (entity, _, _, _, phase, _) in &mut requests {
        if *phase == Phase::Done && !facts.pending(entity) {
            io.commands.entity(entity).insert(Complete);
        }
    }
}

type Restoring<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Original, &'static mut Settings),
    (With<Run>, Or<(With<Complete>, With<Failed>)>),
>;

fn restore(mut requests: Restoring, mut commands: Commands) {
    for (entity, original, mut settings) in &mut requests {
        match &original.0 {
            Some(value) => settings.0.set("CARGO_INCREMENTAL", value.clone()),
            None => settings.0.remove("CARGO_INCREMENTAL"),
        }
        commands.entity(entity).remove::<Original>();
    }
}
