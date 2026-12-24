use std::collections::BTreeSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::cli::CliInvocation;

use super::super::{Completed, Context, EnvText, Io, LatestRead, Reads, Root, Sequence};
use super::{CheckStep, Matrix};
use crate::Settings;
use crate::ci::io::fs::{Publish, Written};
use crate::ci::io::process::{Captured, CapturedText};

pub(super) struct SettlementPlugin;

impl bevy_app::Plugin for SettlementPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (record_start, record_write, record_finish, gate, verify)
                .chain()
                .in_set(CheckStep::Settle),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    record_write_slot_written: Reads<'w, 's, Written, RecordWriteSlot>,
    record_tree_slot_captured: Reads<'w, 's, Captured, RecordTreeSlot>,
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
struct RecordOps<'a>(&'a str);

impl RecordOps<'_> {
    fn valid_name(&self) -> bool {
        let Some(name) = self.0.strip_prefix("ci-check-v2-") else {
            return false;
        };
        let Some((number, name)) = name.split_once('-') else {
            return false;
        };
        let Some((base, name)) = name.split_once('-') else {
            return false;
        };
        let Some((key, digest)) = name.rsplit_once('-') else {
            return false;
        };
        number.parse::<u64>().is_ok_and(|value| value > 0)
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
    }
}
#[derive(Component)]
struct RecordTreeSlot;
#[derive(Component)]
struct RecordWriteSlot;
fn record_start(mut requests: RecordStartRequests<'_, '_>, mut io: Io) {
    for (entity, invocation, context, settings, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.checks-record") {
            continue;
        }
        let name = match EnvText::try_from((&settings.0, "VMUX_CHECK_NAME")) {
            Ok(value) => value.0,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let tree = match EnvText::try_from((&settings.0, "VMUX_CHECK_TREE")) {
            Ok(value) => value.0,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let run = match EnvText::try_from((&settings.0, "GITHUB_RUN_ID")) {
            Ok(value) => value.0,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let attempt = match EnvText::try_from((&settings.0, "GITHUB_RUN_ATTEMPT")) {
            Ok(value) => value.0,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        if !RecordOps(&name).valid_name()
            || !super::CheckSha::from(tree.as_str()).0
            || !run.bytes().all(|byte| byte.is_ascii_digit())
            || attempt
                .parse::<u64>()
                .ok()
                .filter(|value| *value > 0)
                .is_none()
        {
            io.fail(entity, "Invalid CI check claim identity");
            continue;
        }
        io.request(
            entity,
            &mut sequence,
            crate::ci::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["rev-parse", "HEAD^{tree}"],
            ),
            RecordTreeSlot,
        );
        io.commands.entity(entity).insert(Record {
            name,
            tree,
            run,
            attempt,
        });
    }
}
fn record_write(mut requests: RecordWriteRequests<'_, '_>, mut io: Io, results: Results) {
    for (entity, context, record, mut sequence) in &mut requests {
        let Some(actual) = LatestRead::from((&results.record_tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        match actual {
            Ok(value) if value.trim() == record.tree => {}
            Ok(_) => {
                io.fail(entity, "CI claim checkout differs from planned inputs");
                continue;
            }
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        }
        let value = serde_json :: json ! ({ "version" : 2 , "name" : record . name , "run" : record . run , "attempt" : record . attempt , "tree" : record . tree });
        let bytes = match serde_json::to_vec(&value) {
            Ok(bytes) => bytes,
            Err(error) => {
                io.fail(entity, error.to_string());
                continue;
            }
        };
        io.request(
            entity,
            &mut sequence,
            Publish {
                location: crate::ci::io::fs::Location::new(&context.root, "ci-check-inputs.json"),
                bytes,
                executable: false,
            },
            RecordWriteSlot,
        );
        io.commands.entity(entity).insert(RecordWrite);
    }
}
fn record_finish(requests: RecordFinishRequests<'_, '_>, mut io: Io, results: Results) {
    for entity in &requests {
        if LatestRead::from((&results.record_write_slot_written, entity))
            .0
            .is_some()
        {
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
fn gate(requests: GateRequests<'_, '_>, mut io: Io) {
    for (entity, invocation, settings) in &requests {
        if !(invocation.command == "dx.ci.checks-gate") {
            continue;
        }
        let results = match EnvText::try_from((&settings.0, "VMUX_CI_RESULTS")).and_then(|value| {
            serde_json::from_str::<Value>(&value.0).map_err(|error| error.to_string())
        }) {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let distribution = match EnvText::try_from((&settings.0, "VMUX_CI_DISTRIBUTION")) {
            Ok(value) if value.0 == "true" => true,
            Ok(value) if value.0 == "false" => false,
            _ => {
                io.fail(entity, "Invalid distribution policy");
                continue;
            }
        };
        io.commands.entity(entity).insert(Verification {
            results,
            distribution,
        });
    }
}
fn verify(requests: VerifyRequests<'_, '_>, mut io: Io) {
    for (entity, verification) in &requests {
        match VerificationCheck::try_from(verification) {
            Ok(_) => {
                io.commands.entity(entity).insert(Completed(Ok(0)));
            }
            Err(error) => io.fail(entity, error),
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

type RecordStartRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        &'static Context,
        &'static Settings,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Record>, Without<Completed>),
>;
type RecordWriteRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Context,
        &'static Record,
        &'static mut Sequence,
    ),
    (With<Root>, Without<RecordWrite>, Without<Completed>),
>;
type RecordFinishRequests<'w, 's> =
    Query<'w, 's, Entity, (With<Root>, With<RecordWrite>, Without<Completed>)>;
type GateRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static CliInvocation, &'static Settings),
    (With<Root>, Without<Verification>, Without<Completed>),
>;
type VerifyRequests<'w, 's> =
    Query<'w, 's, (Entity, &'static Verification), (With<Root>, Without<Completed>)>;
