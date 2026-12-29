use super::super::{ActiveRoot, CiStepInvocation, CiStepInvocationItem};
use std::collections::BTreeSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::cli::CliInvocation;

use super::super::{
    Completed, Context, EnvText, IoRequest, LatestRead, ReadFilter, ReadRow, Sequence,
};
use super::{CheckStep, Matrix};
use crate::Settings;
use crate::ci::runtime::io::fs::{Publish, Written};
use crate::ci::runtime::io::process::{Captured, CapturedText};

pub(super) struct SettlementPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Record,
    Verify,
}

impl bevy_app::Plugin for SettlementPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Record, Phase::Verify)
                .chain()
                .in_set(CheckStep::Settle),
        )
        .add_systems(
            Update,
            (record_start, record_write, record_finish)
                .chain()
                .in_set(Phase::Record),
        )
        .add_systems(Update, (gate, verify).chain().in_set(Phase::Verify));
    }
}

#[derive(Component)]
struct Record {
    name: String,
    tree: String,
    run: String,
    attempt: String,
}
#[derive(Component)]
struct RecordWrite;
struct ValidRecordName;

impl TryFrom<&str> for ValidRecordName {
    type Error = &'static str;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let Some(name) = value.strip_prefix("ci-check-v2-") else {
            return Err("Invalid CI check claim identity");
        };
        let Some((number, name)) = name.split_once('-') else {
            return Err("Invalid CI check claim identity");
        };
        let Some((base, name)) = name.split_once('-') else {
            return Err("Invalid CI check claim identity");
        };
        let Some((key, digest)) = name.rsplit_once('-') else {
            return Err("Invalid CI check claim identity");
        };
        if number.parse::<u64>().is_ok_and(|value| value > 0)
            && super::CheckSha::from(base).0
            && matches!(
                key,
                "lint"
                    | "test-rust"
                    | "test-framework"
                    | "test-desktop"
                    | "test-features"
                    | "test-ecs"
                    | "test-tooling"
                    | "website"
            )
            && digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            Ok(Self)
        } else {
            Err("Invalid CI check claim identity")
        }
    }
}
#[derive(Component)]
struct RecordTreeSlot;
#[derive(Component)]
struct RecordWriteSlot;
fn record_start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Record>)>,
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
        if !(invocation.command == "dx.ci.checks-record") {
            continue;
        }
        let name = match EnvText::try_from((&settings.0, "VMUX_CHECK_NAME")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let tree = match EnvText::try_from((&settings.0, "VMUX_CHECK_TREE")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let run = match EnvText::try_from((&settings.0, "GITHUB_RUN_ID")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let attempt = match EnvText::try_from((&settings.0, "GITHUB_RUN_ATTEMPT")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if ValidRecordName::try_from(name.as_str()).is_err()
            || !super::CheckSha::from(tree.as_str()).0
            || !run.bytes().all(|byte| byte.is_ascii_digit())
            || attempt
                .parse::<u64>()
                .ok()
                .filter(|value| *value > 0)
                .is_none()
        {
            commands
                .entity(entity)
                .insert(Completed::from("Invalid CI check claim identity"));
            continue;
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            crate::ci::runtime::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["rev-parse", "HEAD^{tree}"],
            ),
            RecordTreeSlot,
        )));
        commands.entity(entity).insert(Record {
            name,
            tree,
            run,
            attempt,
        });
    }
}
fn record_write(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Record,
            &'static mut Sequence,
        ),
        (ActiveRoot, Without<RecordWrite>),
    >,
    mut commands: Commands,
    record_tree_slot_captured: Query<ReadRow<Captured>, ReadFilter<RecordTreeSlot>>,
) {
    for (entity, context, record, mut sequence) in &mut requests {
        let Some(actual) = LatestRead::from((&record_tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        match actual {
            Ok(value) if value.trim() == record.tree => {}
            Ok(_) => {
                commands.entity(entity).insert(Completed::from(
                    "CI claim checkout differs from planned inputs",
                ));
                continue;
            }
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        }
        let value = serde_json :: json ! ({ "version" : 2 , "name" : record . name , "run" : record . run , "attempt" : record . attempt , "tree" : record . tree });
        let bytes = match serde_json::to_vec(&value) {
            Ok(bytes) => bytes,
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
                    &context.root,
                    "ci-check-inputs.json",
                ),
                bytes,
                executable: false,
            },
            RecordWriteSlot,
        )));
        commands.entity(entity).insert(RecordWrite);
    }
}
fn record_finish(
    requests: Query<'_, '_, Entity, (ActiveRoot, With<RecordWrite>)>,
    mut commands: Commands,
    record_write_slot_written: Query<ReadRow<Written>, ReadFilter<RecordWriteSlot>>,
) {
    for entity in &requests {
        if LatestRead::from((&record_write_slot_written, entity))
            .0
            .is_some()
        {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
fn gate(
    requests: Query<
        '_,
        '_,
        (Entity, &'static CliInvocation, &'static Settings),
        (ActiveRoot, Without<Verification>),
    >,
    mut commands: Commands,
) {
    for (entity, invocation, settings) in &requests {
        if !(invocation.command == "dx.ci.checks-gate") {
            continue;
        }
        let results = match EnvText::try_from((&settings.0, "VMUX_CI_RESULTS")).and_then(|value| {
            serde_json::from_str::<Value>(&value.0).map_err(|error| error.to_string())
        }) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let distribution = match EnvText::try_from((&settings.0, "VMUX_CI_DISTRIBUTION")) {
            Ok(value) if value.0 == "true" => true,
            Ok(value) if value.0 == "false" => false,
            _ => {
                commands
                    .entity(entity)
                    .insert(Completed::from("Invalid distribution policy"));
                continue;
            }
        };
        commands.entity(entity).insert(Verification {
            results,
            distribution,
        });
    }
}
fn verify(
    requests: Query<'_, '_, (Entity, &'static Verification), ActiveRoot>,
    mut commands: Commands,
) {
    for (entity, verification) in &requests {
        match VerificationCheck::try_from(verification) {
            Ok(_) => {
                commands.entity(entity).insert(Completed(Ok(0)));
            }
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
            }
        }
    }
}
#[derive(Component)]
struct Verification {
    results: Value,
    distribution: bool,
}
struct ExpectedResult;

impl TryFrom<(&Value, &str, bool, bool)> for ExpectedResult {
    type Error = String;

    fn try_from(
        (results, name, required, reused): (&Value, &str, bool, bool),
    ) -> Result<Self, String> {
        let expected = if required && !reused {
            "success"
        } else {
            "skipped"
        };
        if results[name]["result"].as_str() != Some(expected) {
            return Err(format!("CI {name}: expected {expected}"));
        }
        Ok(Self)
    }
}

struct OutputFlag(bool);

impl TryFrom<(&Value, &str)> for OutputFlag {
    type Error = String;

    fn try_from((outputs, name): (&Value, &str)) -> Result<Self, String> {
        match outputs[name].as_str() {
            Some("true") => Ok(Self(true)),
            Some("false") => Ok(Self(false)),
            _ => Err(format!("Invalid CI selection: {name}")),
        }
    }
}

struct VerificationCheck;

impl TryFrom<&Verification> for VerificationCheck {
    type Error = String;

    fn try_from(verification: &Verification) -> Result<Self, String> {
        let results = &verification.results;
        let distribution = verification.distribution;
        ExpectedResult::try_from((results, "plan", true, false))?;
        ExpectedResult::try_from((results, "changes", true, false))?;
        let outputs = &results["changes"]["outputs"];
        let code = OutputFlag::try_from((outputs, "code"))?.0;
        let rust = OutputFlag::try_from((outputs, "rust"))?.0;
        let sdk = OutputFlag::try_from((outputs, "contracts"))?.0;
        let desktop = OutputFlag::try_from((outputs, "desktop"))?.0;
        let headless = OutputFlag::try_from((outputs, "headless"))?.0;
        let legacy = OutputFlag::try_from((outputs, "legacy_desktop"))?.0;
        let website = OutputFlag::try_from((outputs, "website"))?.0;
        let macos = OutputFlag::try_from((outputs, "macos"))?.0;
        let ios = OutputFlag::try_from((outputs, "ios"))?.0;
        let tooling = OutputFlag::try_from((outputs, "macos_tooling"))?.0;
        let rust_tooling = OutputFlag::try_from((outputs, "tooling"))?.0;
        let matrix: Matrix =
            serde_json::from_str(outputs["tests"].as_str().ok_or("Missing CI matrix")?)
                .map_err(|error| error.to_string())?;
        if matrix.include.len() > 6
            || outputs["test_count"].as_str() != Some(&matrix.include.len().to_string())
        {
            return Err("Invalid CI test matrix count".into());
        }
        let mut selected = BTreeSet::new();
        for row in &matrix.include {
            if !selected.insert(row.key.as_str()) {
                return Err("Duplicate CI matrix suite".into());
            }
        }
        for (key, required) in [
            ("test-rust", code && rust),
            ("test-desktop", code && desktop),
            ("test-features", code && (headless || legacy)),
            ("test-ecs", code),
            ("test-tooling", code && rust_tooling),
            (super::super::sdk::Sdk::PROFILE.0, code && sdk),
        ] {
            if selected.contains(key) != required {
                return Err(format!("CI matrix differs from required scope: {key}"));
            }
            selected.remove(key);
        }
        if !selected.is_empty() {
            return Err("Unknown CI matrix suite".into());
        }
        ExpectedResult::try_from((results, "tests", !matrix.include.is_empty(), false))?;
        ExpectedResult::try_from((results, "lint", true, false))?;
        let compiler = OutputFlag::try_from((outputs, "compiler_lints"))?.0;
        let reused = match outputs.get("reuse_lint") {
            None => "",
            Some(Value::String(value)) => value.as_str(),
            _ => return Err("Invalid lint reuse identity".into()),
        };
        ExpectedResult::try_from((results, "lint-rust", code, !reused.is_empty()))?;
        ExpectedResult::try_from((results, "lint-ecs", code && compiler, !reused.is_empty()))?;
        ExpectedResult::try_from((
            results,
            "website",
            website,
            outputs["reuse_website"]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
        ))?;
        ExpectedResult::try_from((
            results,
            "dx-macos",
            distribution && (macos || ios || tooling),
            false,
        ))?;
        ExpectedResult::try_from((results, "build-mac", distribution && macos, false))?;
        ExpectedResult::try_from((results, "ios-build", ios, false))?;
        Ok(Self)
    }
}
