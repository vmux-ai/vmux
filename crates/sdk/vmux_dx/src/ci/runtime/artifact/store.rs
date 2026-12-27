use super::super::ActiveRoot;
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use super::super::{
    Completed, Context, ForwardArgs, IoEmit, IoRequest, LatestRead, ReadFilter, ReadRow, Sequence,
};
use super::{
    ArtifactStep, BinarySlot, BinaryWriteSlot, CacheIdentity, CachedManifest, Identity,
    ManifestSlot, ManifestWriteSlot,
};
use crate::ci::runtime::io::fs::{
    Bytes, Print, ProbeRead, ProbedBytes, Publish, ReadFile, RemoveLink, Written,
};

pub(super) struct StorePlugin;

impl bevy_app::Plugin for StorePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                reuse_start,
                reuse_validate,
                reuse_finish,
                cache_publish_start,
                cache_publish_repair,
                cache_publish_write,
                cache_publish_finish,
            )
                .chain()
                .in_set(ArtifactStep::Store),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    binary_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<BinarySlot>>,
    binary_write_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<BinaryWriteSlot>>,
    manifest_write_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<ManifestWriteSlot>>,
    expected_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<ExpectedSlot>>,
    manifest_slot_probed_bytes: Query<'w, 's, ReadRow<ProbedBytes>, ReadFilter<ManifestSlot>>,
    binary_slot_probed_bytes: Query<'w, 's, ReadRow<ProbedBytes>, ReadFilter<BinarySlot>>,
    reuse_print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<ReusePrintSlot>>,
    repair_directory_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<RepairDirectorySlot>>,
    repair_binary_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<RepairBinarySlot>>,
    repair_manifest_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<RepairManifestSlot>>,
}

#[derive(Component)]
#[require(ReusePhase)]
struct Reuse;
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum ReusePhase {
    #[default]
    Read,
    Install,
    Print,
    Done,
}
#[derive(Component)]
struct ExpectedSlot;
#[derive(Component)]
struct ReusePrintSlot;
fn reuse_start(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Context,
            &'static mut Sequence,
        ),
        (ActiveRoot, Without<Reuse>),
    >,
    mut commands: Commands,
) {
    for (entity, invocation, context, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.cli-reuse") {
            continue;
        }
        let values = ForwardArgs::from(invocation).0;
        if values != [std::ffi::OsString::from(".vmux/cli-cache")] {
            commands
                .entity(entity)
                .insert(Completed::from("CLI cache must be runner-owned"));
            continue;
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-inputs.json",
                ),
                limit: 32768,
            },
            ExpectedSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ProbeRead::from(ReadFile {
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-cache/manifest.json",
                ),
                limit: 32768,
            }),
            ManifestSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ProbeRead::from(ReadFile {
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-cache/vmux",
                ),
                limit: 256 * 1024 * 1024,
            }),
            BinarySlot,
        )));
        commands.entity(entity).insert((Reuse, ReusePhase::Read));
    }
}
fn reuse_validate(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static mut ReusePhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, context, mut phase, mut sequence) in &mut requests {
        if *phase != ReusePhase::Read {
            continue;
        }
        let Some(expected) = LatestRead::from((&results.expected_slot_bytes, entity)).0 else {
            continue;
        };
        let Some(manifest) = LatestRead::from((&results.manifest_slot_probed_bytes, entity)).0
        else {
            continue;
        };
        let Some(binary) = LatestRead::from((&results.binary_slot_probed_bytes, entity)).0 else {
            continue;
        };
        let expected: CacheIdentity = match serde_json::from_slice(&expected.0) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        let reused_binary = match (&manifest.0, &binary.0) {
            (Ok(manifest), Ok(binary)) => {
                match serde_json::from_slice::<CachedManifest>(manifest) {
                    Ok(manifest)
                        if manifest.identity == expected
                            && Identity::checksum(binary).ok().as_deref()
                                == Some(manifest.sha256.as_str()) =>
                    {
                        Some(binary.clone())
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(bytes) = reused_binary {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                Publish {
                    location: crate::ci::runtime::io::fs::Location::new(
                        &context.root,
                        ".vmux/bin/vmux",
                    ),
                    bytes,
                    executable: true,
                },
                BinaryWriteSlot,
            )));
            *phase = ReusePhase::Install;
        } else {
            commands.spawn(IoEmit::from((
                entity,
                &mut *sequence,
                Print(b"reused=false\n".to_vec()),
                ReusePrintSlot,
            )));
            *phase = ReusePhase::Print;
        }
    }
}
fn reuse_finish(
    mut requests: Query<
        '_,
        '_,
        (Entity, &'static mut ReusePhase, &'static mut Sequence),
        (ActiveRoot, With<Reuse>),
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, mut phase, mut sequence) in &mut requests {
        if *phase == ReusePhase::Install
            && LatestRead::from((&results.binary_write_slot_written, entity))
                .0
                .is_some()
        {
            commands.spawn(IoEmit::from((
                entity,
                &mut *sequence,
                Print(b"reused=true\n".to_vec()),
                ReusePrintSlot,
            )));
            *phase = ReusePhase::Print;
        } else if *phase == ReusePhase::Print
            && LatestRead::from((&results.reuse_print_slot_written, entity))
                .0
                .is_some()
        {
            *phase = ReusePhase::Done;
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
#[derive(Component)]
#[require(CachePublishPhase)]
struct CachePublisher;
#[derive(Component)]
struct CachePublished;
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum CachePublishPhase {
    #[default]
    Directory,
    Leaves,
    Read,
}
#[derive(Component)]
struct RepairDirectorySlot;
#[derive(Component)]
struct RepairBinarySlot;
#[derive(Component)]
struct RepairManifestSlot;
fn cache_publish_start(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Context,
            &'static mut Sequence,
        ),
        (ActiveRoot, Without<CachePublisher>),
    >,
    mut commands: Commands,
) {
    for (entity, invocation, context, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.cli-publish") {
            continue;
        }
        let values = ForwardArgs::from(invocation).0;
        if values != [std::ffi::OsString::from(".vmux/cli-cache")] {
            commands
                .entity(entity)
                .insert(Completed::from("CLI cache must be runner-owned"));
            continue;
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-inputs.json",
                ),
                limit: 32768,
            },
            ExpectedSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/bin/vmux",
                ),
                limit: 256 * 1024 * 1024,
            },
            BinarySlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            RemoveLink(crate::ci::runtime::io::fs::Location::new(
                &context.root,
                ".vmux/cli-cache",
            )),
            RepairDirectorySlot,
        )));
        commands
            .entity(entity)
            .insert((CachePublisher, CachePublishPhase::Directory));
    }
}
fn cache_publish_repair(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static mut CachePublishPhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, context, mut phase, mut sequence) in &mut requests {
        if *phase == CachePublishPhase::Directory
            && LatestRead::from((&results.repair_directory_slot_written, entity))
                .0
                .is_some()
        {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                RemoveLink(crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-cache/vmux",
                )),
                RepairBinarySlot,
            )));
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                RemoveLink(crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-cache/manifest.json",
                )),
                RepairManifestSlot,
            )));
            *phase = CachePublishPhase::Leaves;
        } else if *phase == CachePublishPhase::Leaves
            && LatestRead::from((&results.repair_binary_slot_written, entity))
                .0
                .is_some()
            && LatestRead::from((&results.repair_manifest_slot_written, entity))
                .0
                .is_some()
        {
            *phase = CachePublishPhase::Read;
        }
    }
}
fn cache_publish_write(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static CachePublishPhase,
            &'static mut Sequence,
        ),
        (ActiveRoot, With<CachePublisher>, Without<CachePublished>),
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, context, phase, mut sequence) in &mut requests {
        if *phase != CachePublishPhase::Read {
            continue;
        }
        let Some(expected) = LatestRead::from((&results.expected_slot_bytes, entity)).0 else {
            continue;
        };
        let Some(binary) = LatestRead::from((&results.binary_slot_bytes, entity)).0 else {
            continue;
        };
        let identity: CacheIdentity = match serde_json::from_slice(&expected.0) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        let sha256 = match Identity::checksum(&binary.0) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let manifest = CachedManifest { identity, sha256 };
        let manifest_bytes = match serde_json::to_vec(&manifest) {
            Ok(bytes) => bytes,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        let bytes = binary.0.clone();
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Publish {
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-cache/vmux",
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
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    ".vmux/cli-cache/manifest.json",
                ),
                bytes: manifest_bytes,
                executable: false,
            },
            ManifestWriteSlot,
        )));
        commands.entity(entity).insert(CachePublished);
    }
}
fn cache_publish_finish(
    requests: Query<'_, '_, Entity, (ActiveRoot, With<CachePublished>)>,
    mut commands: Commands,
    results: Results,
) {
    for entity in &requests {
        if LatestRead::from((&results.binary_write_slot_written, entity))
            .0
            .is_some()
            && LatestRead::from((&results.manifest_write_slot_written, entity))
                .0
                .is_some()
        {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
