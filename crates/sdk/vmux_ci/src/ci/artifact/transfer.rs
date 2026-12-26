use super::super::{ActiveRoot, CiStepInvocation, CiStepInvocationItem};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use super::super::{
    Completed, Context, ForwardArgs, IoEmit, IoRequest, LatestRead, ReadFilter, ReadRow, Root,
    Sequence,
};
use super::{
    ArtifactStep, BinarySlot, BinaryWriteSlot, Identity, Manifest, ManifestSlot, ManifestWriteSlot,
    PrintSlot, ToolchainSlot, TreeSlot,
};
use crate::ci::io::fs::{Bytes, Print, Publish, ReadFile, Written};
use crate::ci::io::process::{Captured, CapturedText};
use vmux_dx::Settings;

pub(super) struct TransferPlugin;

impl bevy_app::Plugin for TransferPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                publish_start,
                install_start,
                identity,
                publish,
                install,
                finish,
                flags,
            )
                .chain()
                .in_set(ArtifactStep::Transfer),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    toolchain_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<ToolchainSlot>>,
    binary_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<BinarySlot>>,
    manifest_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<ManifestSlot>>,
    binary_write_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<BinaryWriteSlot>>,
    manifest_write_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<ManifestWriteSlot>>,
    print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<PrintSlot>>,
    tree_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<TreeSlot>>,
}

#[derive(Component)]
struct Current(Identity);
#[derive(Component)]
#[require(PublishPhase)]
struct Publisher {
    directory: PathBuf,
}
#[derive(Component)]
#[require(InstallPhase)]
struct Installer;
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum PublishPhase {
    #[default]
    Identity,
    Write,
    Done,
}
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum InstallPhase {
    #[default]
    Identity,
    Write,
    Done,
}

fn publish_start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Publisher>)>,
    mut commands: Commands,
) {
    for CiStepInvocationItem {
        entity,
        invocation,
        context,
        settings,
        mut sequence,
    } in &mut requests
    {
        if !(invocation.command == "dx.ci.artifact-publish") {
            continue;
        }
        let values = ForwardArgs::from(invocation).0;
        if values.len() != 2 {
            commands.entity(entity).insert(Completed::from(
                "artifact-publish requires binary and directory",
            ));
            continue;
        }
        let directory = PathBuf::from(&values[1]);
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["rev-parse", "HEAD^{tree}"],
            ),
            TreeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::io::fs::Location::new(&context.root, "rust-toolchain.toml"),
                limit: 4096,
            },
            ToolchainSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::io::fs::Location::new(
                    &context.root,
                    PathBuf::from(&values[0]),
                ),
                limit: 256 * 1024 * 1024,
            },
            BinarySlot,
        )));
        commands
            .entity(entity)
            .insert((Publisher { directory }, PublishPhase::Identity));
    }
}
fn install_start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Installer>)>,
    mut commands: Commands,
) {
    for CiStepInvocationItem {
        entity,
        invocation,
        context,
        settings,
        mut sequence,
    } in &mut requests
    {
        if !(invocation.command == "dx.ci.artifact-install") {
            continue;
        }
        let values = ForwardArgs::from(invocation).0;
        if values.len() != 1 {
            commands
                .entity(entity)
                .insert(Completed::from("artifact-install requires directory"));
            continue;
        }
        let directory = PathBuf::from(&values[0]);
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["rev-parse", "HEAD^{tree}"],
            ),
            TreeSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::io::fs::Location::new(&context.root, "rust-toolchain.toml"),
                limit: 4096,
            },
            ToolchainSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::io::fs::Location::new(
                    &context.root,
                    directory.join("manifest.json"),
                ),
                limit: 32768,
            },
            ManifestSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::io::fs::Location::new(&context.root, directory.join("vmux")),
                limit: 256 * 1024 * 1024,
            },
            BinarySlot,
        )));
        commands
            .entity(entity)
            .insert((Installer, InstallPhase::Identity));
    }
}
fn identity(
    requests: Query<
        '_,
        '_,
        (Entity, &'static Settings),
        (
            With<Root>,
            Or<(With<Publisher>, With<Installer>)>,
            Without<Current>,
            Without<Completed>,
        ),
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, settings) in &requests {
        let Some(tree) = LatestRead::from((&results.tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(toolchain) = LatestRead::from((&results.toolchain_slot_bytes, entity)).0 else {
            continue;
        };
        let identity =
            match tree.and_then(|tree| Identity::from_inputs(settings, tree, &toolchain.0)) {
                Ok(value) => value,
                Err(error) => {
                    commands.entity(entity).insert(Completed::from(error));
                    continue;
                }
            };
        commands.entity(entity).insert(Current(identity));
    }
}
fn publish(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Publisher,
            &'static Current,
            &'static mut PublishPhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, context, publisher, current, mut phase, mut sequence) in &mut requests {
        if *phase != PublishPhase::Identity {
            continue;
        }
        let Some(binary) = LatestRead::from((&results.binary_slot_bytes, entity)).0 else {
            continue;
        };
        let checksum = match Identity::checksum(&binary.0) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let bytes = binary.0.clone();
        let manifest = Manifest {
            identity: current.0.clone(),
            sha256: checksum,
        };
        let encoded = match serde_json::to_vec(&manifest) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Publish {
                location: crate::ci::io::fs::Location::new(
                    &context.root,
                    publisher.directory.join("vmux"),
                ),
                bytes,
                executable: true,
            },
            BinaryWriteSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Publish {
                location: crate::ci::io::fs::Location::new(
                    &context.root,
                    publisher.directory.join("manifest.json"),
                ),
                bytes: encoded,
                executable: false,
            },
            ManifestWriteSlot,
        )));
        *phase = PublishPhase::Write;
    }
}
fn install(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Current,
            &'static mut InstallPhase,
            &'static mut Sequence,
        ),
        (ActiveRoot, With<Installer>),
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, context, current, mut phase, mut sequence) in &mut requests {
        if *phase != InstallPhase::Identity {
            continue;
        }
        let Some(encoded) = LatestRead::from((&results.manifest_slot_bytes, entity)).0 else {
            continue;
        };
        let Some(binary) = LatestRead::from((&results.binary_slot_bytes, entity)).0 else {
            continue;
        };
        let manifest: Manifest = match serde_json::from_slice(&encoded.0) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        if manifest.identity != current.0 {
            commands.entity(entity).insert(Completed::from(
                "CLI artifact provenance differs from this job",
            ));
            continue;
        }
        let checksum = match Identity::checksum(&binary.0) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if checksum != manifest.sha256 {
            commands
                .entity(entity)
                .insert(Completed::from("CLI artifact checksum mismatch"));
            continue;
        }
        let bytes = binary.0.clone();
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Publish {
                location: crate::ci::io::fs::Location::new(&context.root, ".vmux/bin/vmux"),
                bytes,
                executable: true,
            },
            BinaryWriteSlot,
        )));
        *phase = InstallPhase::Write;
    }
}
fn finish(
    mut publishers: Query<
        '_,
        '_,
        (Entity, &'static mut PublishPhase),
        (ActiveRoot, With<Publisher>),
    >,
    mut installers: Query<
        '_,
        '_,
        (Entity, &'static mut InstallPhase),
        (ActiveRoot, With<Installer>),
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, mut phase) in &mut publishers {
        if *phase == PublishPhase::Write
            && LatestRead::from((&results.binary_write_slot_written, entity))
                .0
                .is_some()
            && LatestRead::from((&results.manifest_write_slot_written, entity))
                .0
                .is_some()
        {
            *phase = PublishPhase::Done;
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
    for (entity, mut phase) in &mut installers {
        if *phase == InstallPhase::Write
            && LatestRead::from((&results.binary_write_slot_written, entity))
                .0
                .is_some()
        {
            *phase = InstallPhase::Done;
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
fn flags(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Settings,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    captures: Query<
        (&ChildOf, Has<PrintSlot>),
        (With<crate::ci::io::Owner>, Without<crate::ci::Root>),
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, invocation, settings, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.fast-rust") {
            continue;
        }
        if LatestRead::from((&results.print_slot_written, entity))
            .0
            .is_some()
        {
            commands.entity(entity).insert(Completed(Ok(0)));
            continue;
        }
        if captures
            .iter()
            .any(|(parent, has_slot)| parent.parent() == entity && has_slot)
        {
            continue;
        }
        let mut values = BTreeMap::from([("CARGO_PROFILE_DEV_LTO", "off".to_owned())]);
        if let Some(encoded) = settings
            .0
            .get("CARGO_ENCODED_RUSTFLAGS")
            .and_then(OsStr::to_str)
        {
            let separator = if encoded.is_empty() { "" } else { "\x1f" };
            values.insert(
                "CARGO_ENCODED_RUSTFLAGS",
                format!("{encoded}{separator}-C\x1fopt-level=1\x1f-C\x1fcodegen-units=16"),
            );
        } else {
            let original = settings
                .0
                .get("RUSTFLAGS")
                .and_then(OsStr::to_str)
                .unwrap_or("");
            let separator = if original.is_empty() { "" } else { " " };
            values.insert(
                "RUSTFLAGS",
                format!("{original}{separator}-C opt-level=1 -C codegen-units=16"),
            );
        }
        let mut output = String::new();
        for (name, value) in values {
            if value.contains(['\r', '\n']) {
                commands
                    .entity(entity)
                    .insert(Completed::from("Invalid multiline Rust flags"));
                output.clear();
                break;
            }
            output.push_str(&format!("{name}={value}\n"));
        }
        if !output.is_empty() {
            commands.spawn(IoEmit::from((
                entity,
                &mut *sequence,
                Print(output.into_bytes()),
                PrintSlot,
            )));
        }
    }
}
