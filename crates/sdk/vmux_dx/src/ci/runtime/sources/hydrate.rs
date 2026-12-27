use super::super::{ActiveRoot, CiStepInvocation, CiStepInvocationItem};
use std::ffi::OsStr;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use super::super::{
    Completed, Context, EnvText, IoRequest, LatestRead, PendingRead, ReadFilter, ReadRow, Sequence,
};
use super::{FactsSlot, ListedSlot, Snapshot, SourceStep, SourceTimestamp};
use crate::ci::runtime::io::fs::{
    CapturedSources, OptionalBytes, OptionalRead, Publish, RemoveDirectory, SetTimes, SourceFacts,
    Written,
};
use crate::ci::runtime::io::process::{Captured, CapturedText};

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
    timestamps: Query<'w, 's, ReadRow<Written>, ReadFilter<TimestampSlot>>,
    facts_slot_captured_sources: Query<'w, 's, ReadRow<CapturedSources>, ReadFilter<FactsSlot>>,
    snapshot_slot_optional_bytes: Query<'w, 's, ReadRow<OptionalBytes>, ReadFilter<SnapshotSlot>>,
    receipt_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<ReceiptSlot>>,
    listed_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<ListedSlot>>,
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
fn restore_start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Restore>)>,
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
        if !(invocation.command == "dx.ci.cache-restore") {
            continue;
        }
        let workspace = settings
            .0
            .get("INPUT_WORKSPACE")
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(".");
        let scope = match Context::try_from((context, workspace)) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let snapshot = match EnvText::try_from((&settings.0, "INPUT_SNAPSHOT")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let target = match EnvText::try_from((&settings.0, "INPUT_TARGET")) {
            Ok(value) => PathBuf::from(value.0),
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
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
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &scope.root,
                &settings.0,
                &["ls-files", "-z"],
            ),
            ListedSlot,
        )));
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            OptionalRead {
                location: crate::ci::runtime::io::fs::Location::new(&scope.root, &snapshot),
                limit: 8 * 1024 * 1024,
            },
            SnapshotSlot,
        )));
        commands.entity(entity).insert((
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
fn restore_capture(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Restore,
            &'static mut RestorePhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, restore, mut phase, mut sequence) in &mut requests {
        if *phase != RestorePhase::Listed {
            continue;
        }
        let Some(listed) = LatestRead::from((&results.listed_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let paths = match listed {
            Ok(value) => crate::ci::runtime::sources::NullSeparatedPaths::from(value).0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            SourceFacts {
                root: restore.scope_root.clone(),
                paths,
                target: Some(restore.target.clone()),
            },
            FactsSlot,
        )));
        *phase = RestorePhase::Facts;
    }
}
#[derive(Serialize, Deserialize)]
pub(super) struct Receipt {
    version: u8,
    snapshot: String,
    target: String,
    workspace: String,
    pub(super) restored: Snapshot,
}

impl TryFrom<(&[u8], &Context, &str, &str)> for Receipt {
    type Error = String;

    fn try_from(
        (bytes, context, snapshot, target): (&[u8], &Context, &str, &str),
    ) -> Result<Self, Self::Error> {
        let receipt: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if receipt.version != 1
            || receipt.snapshot != snapshot
            || receipt.target != target
            || receipt.workspace != context.root.to_str().ok_or("CI workspace must be UTF-8")?
            || receipt.restored.version != 2
        {
            return Err("Source cache restore receipt identity differs".into());
        }
        Ok(receipt)
    }
}
#[derive(Component)]
struct RestoredSnapshot(Snapshot);
fn restore_apply(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Restore,
            &'static mut RestorePhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, restore, mut phase, mut sequence) in &mut requests {
        if *phase != RestorePhase::Facts {
            continue;
        }
        let (Some(facts), Some(saved)) = (
            LatestRead::from((&results.facts_slot_captured_sources, entity)).0,
            LatestRead::from((&results.snapshot_slot_optional_bytes, entity)).0,
        ) else {
            continue;
        };
        let facts = facts.clone();
        let saved = Snapshot::read(saved.0.as_ref());
        let scope_root = &restore.scope_root;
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
            if let Some(entry) = restored.files.get_mut(&file.name) {
                entry.mtime = time.to_string();
            }
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                SetTimes {
                    location: crate::ci::runtime::io::fs::Location::new(scope_root, &file.name),
                    accessed: file.accessed,
                    modified: time,
                },
                TimestampSlot,
            )));
        }
        for (name, directory) in &facts.directories {
            let current = &restored.directories[name];
            let time = match saved.directories.get(name) {
                Some(previous) if current.hash.is_some() && previous.hash == current.hash => {
                    TimeParser(&previous.mtime).parse().unwrap_or(changed)
                }
                _ => changed,
            };
            if let Some(entry) = restored.directories.get_mut(name) {
                entry.mtime = time.to_string();
            }
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                SetTimes {
                    location: crate::ci::runtime::io::fs::Location::new(scope_root, name),
                    accessed: directory.accessed,
                    modified: time,
                },
                TimestampSlot,
            )));
        }
        for reference in &facts.git_references {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                SetTimes {
                    location: crate::ci::runtime::io::fs::Location::new(
                        scope_root,
                        &reference.name,
                    ),
                    accessed: reference.accessed,
                    modified: changed,
                },
                TimestampSlot,
            )));
        }
        if !facts.links.is_empty() {
            for entry in &facts.entries {
                if entry.directory
                    && entry
                        .name
                        .file_name()
                        .is_some_and(|name| name == ".fingerprint")
                {
                    commands.spawn(IoRequest::from((
                        entity,
                        &mut *sequence,
                        RemoveDirectory(crate::ci::runtime::io::fs::Location::new(
                            scope_root,
                            entry.name.clone(),
                        )),
                        TimestampSlot,
                    )));
                }
            }
        }
        commands.entity(entity).insert(RestoredSnapshot(restored));
        *phase = RestorePhase::Applying;
    }
}
fn restore_record(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Restore,
            &'static RestoredSnapshot,
            &'static mut RestorePhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, restore, restored, mut phase, mut sequence) in &mut requests {
        if *phase != RestorePhase::Applying {
            continue;
        }
        if PendingRead::from((&results.timestamps, entity)).0 {
            continue;
        }
        if restore.save {
            let Some(target) = restore.target.to_str() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("CI cache target must be UTF-8"));
                continue;
            };
            let Some(workspace) = restore.scope_root.to_str() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("CI workspace must be UTF-8"));
                continue;
            };
            let receipt = Receipt {
                version: 1,
                snapshot: restore.snapshot.clone(),
                target: target.into(),
                workspace: workspace.into(),
                restored: restored.0.clone(),
            };
            let bytes = match serde_json::to_vec(&receipt) {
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
                    location: crate::ci::runtime::io::fs::Location::new(
                        &(Context {
                            root: restore.scope_root.clone(),
                        })
                        .root,
                        &restore.receipt,
                    ),
                    bytes,
                    executable: false,
                },
                ReceiptSlot,
            )));
            *phase = RestorePhase::Recording;
        } else {
            *phase = RestorePhase::Done;
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
fn restore_finish(
    mut requests: Query<'_, '_, (Entity, &'static mut RestorePhase), (ActiveRoot, With<Restore>)>,
    mut commands: Commands,
    results: Results,
) {
    for (entity, mut phase) in &mut requests {
        if *phase == RestorePhase::Recording
            && LatestRead::from((&results.receipt_slot_written, entity))
                .0
                .is_some()
        {
            *phase = RestorePhase::Done;
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
