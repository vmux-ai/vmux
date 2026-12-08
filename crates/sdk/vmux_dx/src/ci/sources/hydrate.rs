use std::ffi::OsStr;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::cli::CliInvocation;

use super::super::{Arguments, Completed, Context, Io, Reads, Root, Sequence};
use super::{FactsSlot, ListedSlot, Snapshot, SourceStep, SourceTimestamp};
use crate::Settings;
use crate::driver::ci::fs::{
    CapturedSources, OptionalBytes, OptionalRead, Publish, RemoveDirectory, SetTimes, SourceFacts,
    Written,
};
use crate::driver::ci::process::Captured;

pub(super) struct HydratePlugin;

impl bevy_app::Plugin for HydratePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                restore_start,
                restore_capture,
                restore_apply,
                restore_record,
                restore_finish,
            )
                .chain()
                .in_set(SourceStep::Restore),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    timestamps: Reads<'w, 's, Written, TimestampSlot>,
    facts_slot_captured_sources: Reads<'w, 's, CapturedSources, FactsSlot>,
    snapshot_slot_optional_bytes: Reads<'w, 's, OptionalBytes, SnapshotSlot>,
    receipt_slot_written: Reads<'w, 's, Written, ReceiptSlot>,
    listed_slot_captured: Reads<'w, 's, Captured, ListedSlot>,
}

#[derive(Clone, Copy)]
struct TimeParser<'a>(&'a str);

impl TimeParser<'_> {
    fn parse(self) -> Option<i128> {
        if self.0.is_empty() || !self.0.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        self.0.parse().ok()
    }
}

#[derive(Component)]
#[require(RestorePhase)]
struct Restore {
    scope_root: PathBuf,
    snapshot: String,
    target: PathBuf,
    receipt: String,
    save: bool,
}
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum RestorePhase {
    #[default]
    Listed,
    Facts,
    Applying,
    Recording,
    Done,
}
#[derive(Component)]
struct SnapshotSlot;
#[derive(Component)]
struct TimestampSlot;
#[derive(Component)]
struct ReceiptSlot;
fn restore_start(mut requests: RestoreStartRequests<'_, '_>, mut io: Io) {
    for (entity, invocation, context, settings, mut sequence) in &mut requests {
        if !invocation.is("dx.ci.cache-restore") {
            continue;
        }
        let workspace = settings
            .0
            .get("INPUT_WORKSPACE")
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(".");
        let scope = match crate::ci::ContextOps(context).scoped(workspace) {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let snapshot = match Arguments::text(&settings.0, "INPUT_SNAPSHOT") {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let target = match Arguments::text(&settings.0, "INPUT_TARGET") {
            Ok(value) => PathBuf::from(value),
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let receipt = settings
            .0
            .get("INPUT_RECEIPT")
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{snapshot}.restore"));
        let save = settings.0.get("INPUT_SAVE") == Some(OsStr::new("true"));
        io.request(
            entity,
            &mut sequence,
            crate::ci::ContextOps(&scope).git(&settings.0, &["ls-files", "-z"]),
            ListedSlot,
        );
        io.request(
            entity,
            &mut sequence,
            OptionalRead {
                location: crate::ci::ContextOps(&scope).location(&snapshot),
                limit: 8 * 1024 * 1024,
            },
            SnapshotSlot,
        );
        io.commands.entity(entity).insert((
            Restore {
                scope_root: scope.root,
                snapshot,
                target,
                receipt,
                save,
            },
            RestorePhase::Listed,
        ));
    }
}
fn restore_capture(mut requests: RestoreCaptureRequests<'_, '_>, mut io: Io, results: Results) {
    for (entity, restore, mut phase, mut sequence) in &mut requests {
        if *phase != RestorePhase::Listed {
            continue;
        }
        let Some(listed) = results
            .listed_slot_captured
            .get(entity)
            .map(|c| crate::driver::ci::process::CapturedText(c).text())
        else {
            continue;
        };
        let paths = match listed {
            Ok(value) => crate::ci::sources::NullSeparatedPaths(value).into_vec(),
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        io.request(
            entity,
            &mut sequence,
            SourceFacts {
                root: restore.scope_root.clone(),
                paths,
                target: Some(restore.target.clone()),
            },
            FactsSlot,
        );
        *phase = RestorePhase::Facts;
    }
}
#[derive(Serialize, Deserialize)]
pub(super) struct Receipt {
    version: u8,
    snapshot: String,
    target: String,
    workspace: String,
    restored: Snapshot,
}
impl Receipt {
    pub(super) fn decode(
        bytes: &[u8],
        context: &Context,
        snapshot: &str,
        target: &str,
    ) -> Result<Snapshot, String> {
        let receipt: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if receipt.version != 1
            || receipt.snapshot != snapshot
            || receipt.target != target
            || receipt.workspace != context.root.to_str().ok_or("CI workspace must be UTF-8")?
            || receipt.restored.version != 2
        {
            return Err("Source cache restore receipt identity differs".into());
        }
        Ok(receipt.restored)
    }
}
#[derive(Component)]
struct RestoredSnapshot(Snapshot);
fn restore_apply(mut requests: RestoreApplyRequests<'_, '_>, mut io: Io, results: Results) {
    for (entity, restore, mut phase, mut sequence) in &mut requests {
        if *phase != RestorePhase::Facts {
            continue;
        }
        let Some(facts) = results.facts_slot_captured_sources.get(entity) else {
            continue;
        };
        let Some(saved) = results.snapshot_slot_optional_bytes.get(entity) else {
            continue;
        };
        let facts = facts.clone();
        let saved = Snapshot::read(saved.0.as_ref());
        let changed = SourceTimestamp::now()
            .0
            .max(Snapshot::compiled(&facts) + 1_000_000_000);
        let mut restored = Snapshot::capture(&facts);
        for file in &facts.files {
            let time = match saved.files.get(&file.name) {
                Some(previous) if previous.hash == file.hash && previous.mode == file.mode => {
                    TimeParser(&previous.mtime).parse().unwrap_or(changed)
                }
                _ => changed,
            };
            restored.files.get_mut(&file.name).unwrap().mtime = time.to_string();
            io.request(
                entity,
                &mut sequence,
                SetTimes {
                    location: crate::ci::ContextOps(&Context {
                        root: restore.scope_root.clone(),
                    })
                    .location(&file.name),
                    accessed: file.accessed,
                    modified: time,
                },
                TimestampSlot,
            );
        }
        for (name, directory) in &facts.directories {
            let current = &restored.directories[name];
            let time = match saved.directories.get(name) {
                Some(previous) if current.hash.is_some() && previous.hash == current.hash => {
                    TimeParser(&previous.mtime).parse().unwrap_or(changed)
                }
                _ => changed,
            };
            restored.directories.get_mut(name).unwrap().mtime = time.to_string();
            io.request(
                entity,
                &mut sequence,
                SetTimes {
                    location: crate::ci::ContextOps(&Context {
                        root: restore.scope_root.clone(),
                    })
                    .location(name),
                    accessed: directory.accessed,
                    modified: time,
                },
                TimestampSlot,
            );
        }
        for reference in &facts.git_references {
            io.request(
                entity,
                &mut sequence,
                SetTimes {
                    location: crate::ci::ContextOps(&Context {
                        root: restore.scope_root.clone(),
                    })
                    .location(&reference.name),
                    accessed: reference.accessed,
                    modified: changed,
                },
                TimestampSlot,
            );
        }
        if !facts.links.is_empty() {
            for entry in &facts.entries {
                if entry.directory
                    && entry
                        .name
                        .file_name()
                        .is_some_and(|name| name == ".fingerprint")
                {
                    io.request(
                        entity,
                        &mut sequence,
                        RemoveDirectory(
                            crate::ci::ContextOps(&Context {
                                root: restore.scope_root.clone(),
                            })
                            .location(entry.name.clone()),
                        ),
                        TimestampSlot,
                    );
                }
            }
        }
        io.commands
            .entity(entity)
            .insert(RestoredSnapshot(restored));
        *phase = RestorePhase::Applying;
    }
}
fn restore_record(mut requests: RestoreRecordRequests<'_, '_>, mut io: Io, results: Results) {
    for (entity, restore, restored, mut phase, mut sequence) in &mut requests {
        if *phase != RestorePhase::Applying {
            continue;
        }
        if results.timestamps.pending(entity) {
            continue;
        }
        if restore.save {
            let receipt = Receipt {
                version: 1,
                snapshot: restore.snapshot.clone(),
                target: restore.target.to_str().unwrap().into(),
                workspace: restore.scope_root.to_str().unwrap().into(),
                restored: restored.0.clone(),
            };
            let bytes = match serde_json::to_vec(&receipt) {
                Ok(value) => value,
                Err(error) => {
                    io.fail(entity, error.to_string());
                    continue;
                }
            };
            io.request(
                entity,
                &mut sequence,
                Publish {
                    location: crate::ci::ContextOps(&Context {
                        root: restore.scope_root.clone(),
                    })
                    .location(&restore.receipt),
                    bytes,
                    executable: false,
                },
                ReceiptSlot,
            );
            *phase = RestorePhase::Recording;
        } else {
            *phase = RestorePhase::Done;
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
fn restore_finish(mut requests: RestoreFinishRequests<'_, '_>, mut io: Io, results: Results) {
    for (entity, mut phase) in &mut requests {
        if *phase == RestorePhase::Recording && results.receipt_slot_written.get(entity).is_some() {
            *phase = RestorePhase::Done;
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

type RestoreStartRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        &'static Context,
        &'static Settings,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Restore>, Without<Completed>),
>;
type RestoreCaptureRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Restore,
        &'static mut RestorePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Completed>),
>;
type RestoreApplyRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Restore,
        &'static mut RestorePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Completed>),
>;
type RestoreRecordRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Restore,
        &'static RestoredSnapshot,
        &'static mut RestorePhase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Completed>),
>;
type RestoreFinishRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut RestorePhase),
    (With<Root>, With<Restore>, Without<Completed>),
>;
