use super::super::{ActiveRoot, CiStepInvocation, CiStepInvocationItem};
use std::collections::BTreeSet;
use std::ffi::OsStr;

use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use super::super::{
    Completed, Context, EnvText, IoEmit, IoRequest, LatestRead, PendingRead, ReadFilter, ReadRow,
    Sequence,
};
use super::hydrate::Receipt;
use super::{
    Configuration, FactsSlot, ListedSlot, NullSeparatedPaths, PrintSlot, PublishedSnapshot,
    Snapshot, SourceStep,
};
use crate::Settings;
use crate::ci::runtime::io::fs::{
    Bytes, CapturedSources, DirectoryFact, DirectoryProbe, Location, OptionalBytes, OptionalRead,
    Print, Publish, ReadFile, RemoveFile, SourceFacts, Written,
};
use crate::ci::runtime::io::process::{Capture, Captured, CapturedText};
use crate::environment::EnvVar;

pub(super) struct PublishPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PublishPhase {
    Checkpoint,
    Validate,
}

impl bevy_app::Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (PublishPhase::Checkpoint, PublishPhase::Validate)
                .chain()
                .in_set(SourceStep::Checkpoint),
        )
        .add_systems(
            Update,
            (
                checkpoint_start,
                checkpoint_capture,
                checkpoint_write,
                checkpoint_finish,
            )
                .chain()
                .in_set(PublishPhase::Checkpoint),
        )
        .add_systems(
            Update,
            (validate, validated).chain().in_set(PublishPhase::Validate),
        );
    }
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
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Checkpoint>)>,
    mut commands: Commands,
) {
    for mut step in &mut requests {
        if step.invocation.command != "dx.ci.cache-checkpoint" {
            continue;
        }
        let (entity, env, seq) = (step.entity, &step.settings.0, &mut *step.sequence);
        let snapshot = EnvVar::from((&env, "INPUT_SNAPSHOT"))
            .0
            .and_then(OsStr::to_str);
        let workspace = snapshot
            .and_then(|_| {
                EnvVar::from((&env, "INPUT_WORKSPACE"))
                    .0
                    .and_then(OsStr::to_str)
            })
            .filter(|value| !value.is_empty())
            .unwrap_or(".");
        let scope = match Context::try_from((step.context, workspace)) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if let Some(snapshot) = snapshot {
            let configuration = Configuration::from((step.settings, workspace, snapshot));
            if !configuration.save {
                let bytes = configuration.to_string().into_bytes();
                commands.spawn(IoEmit::from((entity, &mut *seq, Print(bytes), PrintSlot)));
                let checkpoint = Checkpoint {
                    scope_root: scope.root,
                    configuration: Some(configuration),
                };
                commands
                    .entity(entity)
                    .insert((checkpoint, CheckpointPhase::Done));
                continue;
            }
            let listed = Capture::from((&scope.root, env, &["ls-files", "-z"]));
            let receipt = OptionalRead {
                location: Location::from((&scope.root, &configuration.receipt)),
                limit: 8 * 1024 * 1024,
            };
            commands.spawn(IoRequest::from((entity, &mut *seq, listed, ListedSlot)));
            commands.spawn(IoRequest::from((
                entity,
                &mut *seq,
                receipt,
                CheckpointReceiptSlot,
            )));
            let checkpoint = Checkpoint {
                scope_root: scope.root,
                configuration: Some(configuration),
            };
            commands
                .entity(entity)
                .insert((checkpoint, CheckpointPhase::Listed));
        } else {
            let partition = match EnvText::try_from((env, "VMUX_CACHE_PARTITION")) {
                Ok(value) => value.0,
                Err(error) => {
                    commands.entity(entity).insert(Completed::from(error));
                    continue;
                }
            };
            if !partition
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                commands
                    .entity(entity)
                    .insert(Completed::from("Invalid checkpoint partition"));
                continue;
            }
            let inputs_path = format!(".vmux/source-cache-{partition}.json.inputs");
            let read = ReadFile {
                location: Location::from((&scope.root, inputs_path)),
                limit: 1024 * 1024,
            };
            commands.spawn(IoRequest::from((
                entity,
                &mut *seq,
                read,
                CheckpointConfigurationSlot,
            )));
            let checkpoint = Checkpoint {
                scope_root: scope.root,
                configuration: None,
            };
            commands
                .entity(entity)
                .insert((checkpoint, CheckpointPhase::Configuration));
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
        ActiveRoot,
    >,
    mut commands: Commands,
    checkpoint_configuration_slot_bytes: Query<
        '_,
        '_,
        ReadRow<Bytes>,
        ReadFilter<CheckpointConfigurationSlot>,
    >,
    listed_slot_captured: Query<'_, '_, ReadRow<Captured>, ReadFilter<ListedSlot>>,
) {
    for (entity, settings, mut checkpoint, mut phase, mut sequence) in &mut requests {
        if *phase == CheckpointPhase::Configuration {
            let Some(bytes) = LatestRead::from((&checkpoint_configuration_slot_bytes, entity)).0
            else {
                continue;
            };
            let configuration: Configuration = match serde_json::from_slice(&bytes.0) {
                Ok(value) => value,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Completed::from(error.to_string()));
                    continue;
                }
            };
            if !configuration.save {
                commands.spawn(IoEmit::from((
                    entity,
                    &mut *sequence,
                    Print(configuration.to_string().into_bytes()),
                    PrintSlot,
                )));
                checkpoint.configuration = Some(configuration);
                *phase = CheckpointPhase::Done;
                continue;
            }
            let scope = Context {
                root: checkpoint.scope_root.clone(),
            };
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                Capture::from((&scope.root, &settings.0, &["ls-files", "-z"])),
                ListedSlot,
            )));
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                OptionalRead {
                    location: Location::from((&scope.root, &configuration.receipt)),
                    limit: 8 * 1024 * 1024,
                },
                CheckpointReceiptSlot,
            )));
            checkpoint.configuration = Some(configuration);
            *phase = CheckpointPhase::Listed;
        } else if *phase == CheckpointPhase::Listed {
            let Some(listed) = LatestRead::from((&listed_slot_captured, entity))
                .0
                .map(|c| CapturedText::try_from(c).map(|text| text.0))
            else {
                continue;
            };
            let paths = match listed {
                Ok(value) => NullSeparatedPaths::from(value).0,
                Err(error) => {
                    commands.entity(entity).insert(Completed::from(error));
                    continue;
                }
            };
            let Some(configuration) = checkpoint.configuration.as_ref() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("Missing checkpoint configuration"));
                continue;
            };
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                SourceFacts {
                    root: checkpoint.scope_root.clone(),
                    paths,
                    target: Some(configuration.target.clone().into()),
                },
                FactsSlot,
            )));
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
        ActiveRoot,
    >,
    mut commands: Commands,
    facts_slot_captured_sources: Query<'_, '_, ReadRow<CapturedSources>, ReadFilter<FactsSlot>>,
    checkpoint_receipt_slot_optional_bytes: Query<
        '_,
        '_,
        ReadRow<OptionalBytes>,
        ReadFilter<CheckpointReceiptSlot>,
    >,
) {
    for (entity, checkpoint, mut phase, mut sequence) in &mut requests {
        if *phase != CheckpointPhase::Facts {
            continue;
        }
        let Some(facts) = LatestRead::from((&facts_slot_captured_sources, entity)).0 else {
            continue;
        };
        let Some(receipt) = LatestRead::from((&checkpoint_receipt_slot_optional_bytes, entity)).0
        else {
            continue;
        };
        let Some(receipt) = receipt.0.as_ref() else {
            commands
                .entity(entity)
                .insert(Completed::from("Missing source cache restore receipt"));
            continue;
        };
        let Some(configuration) = checkpoint.configuration.as_ref() else {
            commands
                .entity(entity)
                .insert(Completed::from("Missing checkpoint configuration"));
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
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let mut snapshot = Snapshot::from(facts);
        let _ = PublishedSnapshot::from((&mut snapshot, &receipt, facts));
        let bytes = match serde_json::to_vec(&snapshot) {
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
                location: Location::from((&scope.root, &configuration.snapshot)),
                bytes,
                executable: false,
            },
            CheckpointWriteSlot,
        )));
        commands.spawn(IoEmit::from((
            entity,
            &mut *sequence,
            Print(configuration.to_string().into_bytes()),
            PrintSlot,
        )));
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
        ActiveRoot,
    >,
    mut commands: Commands,
    checkpoint_write_slot_written: Query<'_, '_, ReadRow<Written>, ReadFilter<CheckpointWriteSlot>>,
    print_slot_written: Query<'_, '_, ReadRow<Written>, ReadFilter<PrintSlot>>,
    checkpoint_remove_slot_written: Query<
        '_,
        '_,
        ReadRow<Written>,
        ReadFilter<CheckpointRemoveSlot>,
    >,
) {
    for (entity, checkpoint, mut phase, mut sequence) in &mut requests {
        if *phase == CheckpointPhase::Publish
            && LatestRead::from((&checkpoint_write_slot_written, entity))
                .0
                .is_some()
            && LatestRead::from((&print_slot_written, entity)).0.is_some()
        {
            let Some(configuration) = checkpoint.configuration.as_ref() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("Missing checkpoint configuration"));
                continue;
            };
            let scope = Context {
                root: checkpoint.scope_root.clone(),
            };
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                RemoveFile(Location::from((&scope.root, &configuration.receipt))),
                CheckpointRemoveSlot,
            )));
            *phase = CheckpointPhase::Remove;
        } else if *phase == CheckpointPhase::Remove
            && LatestRead::from((&checkpoint_remove_slot_written, entity))
                .0
                .is_some()
            || *phase == CheckpointPhase::Done
                && LatestRead::from((&print_slot_written, entity)).0.is_some()
        {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
#[derive(Component)]
struct Validating;

#[derive(Component)]
struct ValidationSlot;
fn validate(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Validating>)>,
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
        if !(invocation.command == "dx.ci.cache-validate") {
            continue;
        }
        let mut paths = BTreeSet::from([
            "target".to_owned(),
            ".vmux/cargo".into(),
            ".vmux/ci-cargo".into(),
            ".vmux/lints".into(),
        ]);
        if let Some(target) = EnvVar::from((&settings.0, "VMUX_CACHE_TARGET"))
            .0
            .and_then(OsStr::to_str)
            && !target.is_empty()
        {
            paths.insert(target.into());
        }
        for path in paths {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                DirectoryProbe(Location::from((&context.root, path))),
                ValidationSlot,
            )));
        }
        commands.entity(entity).insert(Validating);
    }
}
fn validated(
    requests: Query<'_, '_, Entity, (ActiveRoot, With<Validating>)>,
    mut commands: Commands,
    validation: Query<'_, '_, ReadRow<DirectoryFact>, ReadFilter<ValidationSlot>>,
) {
    for entity in &requests {
        if PendingRead::from((&validation, entity)).0 {
            continue;
        }
        let mut valid = true;
        for row in &validation {
            if row.owner.0 != entity {
                continue;
            }
            if row.data.is_some_and(|fact| fact.0 == Some(false)) {
                valid = false;
                break;
            }
        }
        if valid {
            commands.entity(entity).insert(Completed(Ok(0)));
        } else {
            commands
                .entity(entity)
                .insert(Completed::from("CI cache target must be a directory"));
        }
    }
}
