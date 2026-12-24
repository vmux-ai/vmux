use std::collections::BTreeSet;
use std::ffi::OsStr;

use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use super::super::{
    Completed, Context, EnvText, Io, LatestRead, PendingRead, ReadFilter, ReadRow, Root, Sequence,
};
use super::hydrate::Receipt;
use super::{Configuration, FactsSlot, ListedSlot, PrintSlot, Snapshot, SourceStep};
use crate::Settings;
use crate::ci::io::fs::{
    Bytes, CapturedSources, DirectoryFact, DirectoryProbe, OptionalBytes, OptionalRead, Print,
    Publish, ReadFile, RemoveFile, SourceFacts, Written,
};
use crate::ci::io::process::{Captured, CapturedText};

pub(super) struct PublishPlugin;

impl bevy_app::Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                checkpoint_start,
                checkpoint_capture,
                checkpoint_write,
                checkpoint_finish,
                validate,
                validated,
            )
                .chain()
                .in_set(SourceStep::Checkpoint),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    validation: Query<'w, 's, ReadRow<DirectoryFact>, ReadFilter<ValidationSlot>>,
    facts_slot_captured_sources: Query<'w, 's, ReadRow<CapturedSources>, ReadFilter<FactsSlot>>,
    print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<PrintSlot>>,
    checkpoint_configuration_slot_bytes:
        Query<'w, 's, ReadRow<Bytes>, ReadFilter<CheckpointConfigurationSlot>>,
    checkpoint_receipt_slot_optional_bytes:
        Query<'w, 's, ReadRow<OptionalBytes>, ReadFilter<CheckpointReceiptSlot>>,
    checkpoint_write_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<CheckpointWriteSlot>>,
    checkpoint_remove_slot_written:
        Query<'w, 's, ReadRow<Written>, ReadFilter<CheckpointRemoveSlot>>,
    listed_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<ListedSlot>>,
}

#[derive(Component)]
#[require(CheckpointPhase)]
struct Checkpoint {
    scope_root: PathBuf,
    configuration: Option<Configuration>,
}
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
enum CheckpointPhase {
    #[default]
    Configuration,
    Listed,
    Facts,
    Publish,
    Remove,
    Done,
}
#[derive(Component)]
struct CheckpointConfigurationSlot;
#[derive(Component)]
struct CheckpointReceiptSlot;
#[derive(Component)]
struct CheckpointWriteSlot;
#[derive(Component)]
struct CheckpointRemoveSlot;
fn checkpoint_start(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Context,
            &'static Settings,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Checkpoint>, Without<Completed>),
    >,
    mut io: Io,
) {
    for (entity, invocation, context, settings, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.cache-checkpoint") {
            continue;
        }
        let workspace = if settings.0.present("INPUT_SNAPSHOT") {
            settings
                .0
                .get("INPUT_WORKSPACE")
                .and_then(OsStr::to_str)
                .filter(|value| !value.is_empty())
                .unwrap_or(".")
        } else {
            "."
        };
        let scope = match crate::ci::Context::try_from((context, workspace)) {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        if let Some(snapshot) = settings.0.get("INPUT_SNAPSHOT").and_then(OsStr::to_str) {
            let configuration = Configuration::direct(settings, workspace, snapshot);
            if !configuration.save {
                io.emit(
                    entity,
                    &mut sequence,
                    Print(configuration.output().into_bytes()),
                    PrintSlot,
                );
                io.commands.entity(entity).insert((
                    Checkpoint {
                        scope_root: scope.root,
                        configuration: Some(configuration),
                    },
                    CheckpointPhase::Done,
                ));
                continue;
            }
            io.request(
                entity,
                &mut sequence,
                crate::ci::io::process::Capture::git(&scope.root, &settings.0, &["ls-files", "-z"]),
                ListedSlot,
            );
            io.request(
                entity,
                &mut sequence,
                OptionalRead {
                    location: crate::ci::io::fs::Location::new(&scope.root, &configuration.receipt),
                    limit: 8 * 1024 * 1024,
                },
                CheckpointReceiptSlot,
            );
            io.commands.entity(entity).insert((
                Checkpoint {
                    scope_root: scope.root,
                    configuration: Some(configuration),
                },
                CheckpointPhase::Listed,
            ));
        } else {
            let partition = match EnvText::try_from((&settings.0, "VMUX_CACHE_PARTITION")) {
                Ok(value) => value.0,
                Err(error) => {
                    io.fail(entity, error);
                    continue;
                }
            };
            if !partition
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                io.fail(entity, "Invalid checkpoint partition");
                continue;
            }
            io.request(
                entity,
                &mut sequence,
                ReadFile {
                    location: crate::ci::io::fs::Location::new(
                        &scope.root,
                        format!(".vmux/source-cache-{partition}.json.inputs"),
                    ),
                    limit: 1024 * 1024,
                },
                CheckpointConfigurationSlot,
            );
            io.commands.entity(entity).insert((
                Checkpoint {
                    scope_root: scope.root,
                    configuration: None,
                },
                CheckpointPhase::Configuration,
            ));
        }
    }
}
fn checkpoint_capture(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Settings,
            &'static mut Checkpoint,
            &'static mut CheckpointPhase,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, settings, mut checkpoint, mut phase, mut sequence) in &mut requests {
        if *phase == CheckpointPhase::Configuration {
            let Some(bytes) =
                LatestRead::from((&results.checkpoint_configuration_slot_bytes, entity)).0
            else {
                continue;
            };
            let configuration: Configuration = match serde_json::from_slice(&bytes.0) {
                Ok(value) => value,
                Err(error) => {
                    io.fail(entity, error.to_string());
                    continue;
                }
            };
            if !configuration.save {
                io.emit(
                    entity,
                    &mut sequence,
                    Print(configuration.output().into_bytes()),
                    PrintSlot,
                );
                checkpoint.configuration = Some(configuration);
                *phase = CheckpointPhase::Done;
                continue;
            }
            let scope = Context {
                root: checkpoint.scope_root.clone(),
            };
            io.request(
                entity,
                &mut sequence,
                crate::ci::io::process::Capture::git(&scope.root, &settings.0, &["ls-files", "-z"]),
                ListedSlot,
            );
            io.request(
                entity,
                &mut sequence,
                OptionalRead {
                    location: crate::ci::io::fs::Location::new(&scope.root, &configuration.receipt),
                    limit: 8 * 1024 * 1024,
                },
                CheckpointReceiptSlot,
            );
            checkpoint.configuration = Some(configuration);
            *phase = CheckpointPhase::Listed;
        } else if *phase == CheckpointPhase::Listed {
            let Some(listed) = LatestRead::from((&results.listed_slot_captured, entity))
                .0
                .map(|c| CapturedText::try_from(c).map(|text| text.0))
            else {
                continue;
            };
            let paths = match listed {
                Ok(value) => crate::ci::sources::NullSeparatedPaths::from(value).0,
                Err(error) => {
                    io.fail(entity, error);
                    continue;
                }
            };
            let Some(configuration) = checkpoint.configuration.as_ref() else {
                io.fail(entity, "Missing checkpoint configuration");
                continue;
            };
            io.request(
                entity,
                &mut sequence,
                SourceFacts {
                    root: checkpoint.scope_root.clone(),
                    paths,
                    target: Some(configuration.target.clone().into()),
                },
                FactsSlot,
            );
            *phase = CheckpointPhase::Facts;
        }
    }
}
fn checkpoint_write(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Checkpoint,
            &'static mut CheckpointPhase,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, checkpoint, mut phase, mut sequence) in &mut requests {
        if *phase != CheckpointPhase::Facts {
            continue;
        }
        let Some(facts) = LatestRead::from((&results.facts_slot_captured_sources, entity)).0 else {
            continue;
        };
        let Some(receipt) =
            LatestRead::from((&results.checkpoint_receipt_slot_optional_bytes, entity)).0
        else {
            continue;
        };
        let Some(receipt) = receipt.0.as_ref() else {
            io.fail(entity, "Missing source cache restore receipt");
            continue;
        };
        let Some(configuration) = checkpoint.configuration.as_ref() else {
            io.fail(entity, "Missing checkpoint configuration");
            continue;
        };
        let scope = Context {
            root: checkpoint.scope_root.clone(),
        };
        let receipt = match Receipt::try_from((
            receipt.as_slice(),
            &scope,
            configuration.snapshot.as_str(),
            configuration.target.as_str(),
        )) {
            Ok(value) => value.restored,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let mut snapshot = Snapshot::capture(facts);
        snapshot.publication(&receipt, facts);
        let bytes = match serde_json::to_vec(&snapshot) {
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
                location: crate::ci::io::fs::Location::new(&scope.root, &configuration.snapshot),
                bytes,
                executable: false,
            },
            CheckpointWriteSlot,
        );
        io.emit(
            entity,
            &mut sequence,
            Print(configuration.output().into_bytes()),
            PrintSlot,
        );
        *phase = CheckpointPhase::Publish;
    }
}
fn checkpoint_finish(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Checkpoint,
            &'static mut CheckpointPhase,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, checkpoint, mut phase, mut sequence) in &mut requests {
        if *phase == CheckpointPhase::Publish
            && LatestRead::from((&results.checkpoint_write_slot_written, entity))
                .0
                .is_some()
            && LatestRead::from((&results.print_slot_written, entity))
                .0
                .is_some()
        {
            let Some(configuration) = checkpoint.configuration.as_ref() else {
                io.fail(entity, "Missing checkpoint configuration");
                continue;
            };
            let scope = Context {
                root: checkpoint.scope_root.clone(),
            };
            io.request(
                entity,
                &mut sequence,
                RemoveFile(crate::ci::io::fs::Location::new(
                    &scope.root,
                    &configuration.receipt,
                )),
                CheckpointRemoveSlot,
            );
            *phase = CheckpointPhase::Remove;
        } else if *phase == CheckpointPhase::Remove
            && LatestRead::from((&results.checkpoint_remove_slot_written, entity))
                .0
                .is_some()
            || *phase == CheckpointPhase::Done
                && LatestRead::from((&results.print_slot_written, entity))
                    .0
                    .is_some()
        {
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
#[derive(Component)]
struct Validating;

#[derive(Component)]
struct ValidationSlot;
fn validate(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Context,
            &'static Settings,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Validating>, Without<Completed>),
    >,
    mut io: Io,
) {
    for (entity, invocation, context, settings, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.cache-validate") {
            continue;
        }
        let mut paths = BTreeSet::from([
            "target".to_owned(),
            ".vmux/cargo".into(),
            ".vmux/ci-cargo".into(),
            ".vmux/lints".into(),
        ]);
        if let Some(target) = settings.0.get("VMUX_CACHE_TARGET").and_then(OsStr::to_str)
            && !target.is_empty()
        {
            paths.insert(target.into());
        }
        for path in paths {
            io.request(
                entity,
                &mut sequence,
                DirectoryProbe(crate::ci::io::fs::Location::new(&context.root, path)),
                ValidationSlot,
            );
        }
        io.commands.entity(entity).insert(Validating);
    }
}
fn validated(
    requests: Query<'_, '_, Entity, (With<Root>, With<Validating>, Without<Completed>)>,
    mut io: Io,
    results: Results,
) {
    for entity in &requests {
        if PendingRead::from((&results.validation, entity)).0 {
            continue;
        }
        let mut valid = true;
        for (owner, _, _, _, data) in &results.validation {
            if owner.0 != entity {
                continue;
            }
            if data.is_some_and(|fact| fact.0 == Some(false)) {
                valid = false;
                break;
            }
        }
        if valid {
            io.commands.entity(entity).insert(Completed(Ok(0)));
        } else {
            io.fail(entity, "CI cache target must be a directory");
        }
    }
}
