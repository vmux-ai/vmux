use std::collections::BTreeSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::cli::CliInvocation;

use super::super::{Arguments, Completed, Context, Io, Reads, Root, Sequence};
use super::{CheckStep, Matrix};
use crate::Settings;
use crate::driver::ci::fs::{Publish, Written};
use crate::driver::ci::process::Captured;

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
struct RecordOps<'a>(#[allow(dead_code)] &'a Record);

impl RecordOps<'_> {
    fn valid_name(name: &str) -> bool {
        let Some(name) = name.strip_prefix("ci-check-v2-") else {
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
            && super::ChecksOps::sha(base)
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
        if !vmux_ecs::cli::CliInvocationOps(invocation).is("dx.ci.checks-record") {
            continue;
        }
        let name = match Arguments::text(&settings.0, "VMUX_CHECK_NAME") {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let tree = match Arguments::text(&settings.0, "VMUX_CHECK_TREE") {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let run = match Arguments::text(&settings.0, "GITHUB_RUN_ID") {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let attempt = match Arguments::text(&settings.0, "GITHUB_RUN_ATTEMPT") {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        if !RecordOps::valid_name(&name)
            || !super::ChecksOps::sha(&tree)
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
            crate::ci::ContextOps(context).git(&settings.0, &["rev-parse", "HEAD^{tree}"]),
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
        let Some(actual) = results
            .record_tree_slot_captured
            .get(entity)
            .map(|c| crate::driver::ci::process::CapturedText(c).text())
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
        io.request(
            entity,
            &mut sequence,
            Publish {
                location: crate::ci::ContextOps(context).location("ci-check-inputs.json"),
                bytes: serde_json::to_vec(&value).unwrap(),
                executable: false,
            },
            RecordWriteSlot,
        );
        io.commands.entity(entity).insert(RecordWrite);
    }
}
fn record_finish(requests: RecordFinishRequests<'_, '_>, mut io: Io, results: Results) {
    for entity in &requests {
        if results.record_write_slot_written.get(entity).is_some() {
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}
fn gate(requests: GateRequests<'_, '_>, mut io: Io) {
    for (entity, invocation, settings) in &requests {
        if !vmux_ecs::cli::CliInvocationOps(invocation).is("dx.ci.checks-gate") {
            continue;
        }
        let results = match Arguments::text(&settings.0, "VMUX_CI_RESULTS").and_then(|value| {
            serde_json::from_str::<Value>(&value).map_err(|error| error.to_string())
        }) {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let distribution = match Arguments::text(&settings.0, "VMUX_CI_DISTRIBUTION") {
            Ok(value) if value == "true" => true,
            Ok(value) if value == "false" => false,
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
        match VerificationOps::check(&verification.results, verification.distribution) {
            Ok(()) => {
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
struct VerificationOps<'a>(#[allow(dead_code)] &'a Verification);

impl VerificationOps<'_> {
    fn result(results: &Value, name: &str, required: bool, reused: bool) -> Result<(), String> {
        let expected = if required && !reused {
            "success"
        } else {
            "skipped"
        };
        if results[name]["result"].as_str() != Some(expected) {
            return Err(format!("CI {name}: expected {expected}"));
        }
        Ok(())
    }
    fn boolean(outputs: &Value, name: &str) -> Result<bool, String> {
        match outputs[name].as_str() {
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            _ => Err(format!("Invalid CI selection: {name}")),
        }
    }
    fn check(results: &Value, distribution: bool) -> Result<(), String> {
        Self::result(results, "plan", true, false)?;
        Self::result(results, "changes", true, false)?;
        let outputs = &results["changes"]["outputs"];
        let code = Self::boolean(outputs, "code")?;
        let rust = Self::boolean(outputs, "rust")?;
        let sdk = Self::boolean(outputs, "contracts")?;
        let desktop = Self::boolean(outputs, "desktop")?;
        let headless = Self::boolean(outputs, "headless")?;
        let legacy = Self::boolean(outputs, "legacy_desktop")?;
        let website = Self::boolean(outputs, "website")?;
        let macos = Self::boolean(outputs, "macos")?;
        let ios = Self::boolean(outputs, "ios")?;
        let tooling = Self::boolean(outputs, "macos_tooling")?;
        let rust_tooling = Self::boolean(outputs, "tooling")?;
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
        Self::result(results, "tests", !matrix.include.is_empty(), false)?;
        Self::result(results, "lint", true, false)?;
        let compiler = Self::boolean(outputs, "compiler_lints")?;
        let reused = match outputs.get("reuse_lint") {
            None => "",
            Some(Value::String(value)) => value.as_str(),
            _ => return Err("Invalid lint reuse identity".into()),
        };
        Self::result(results, "lint-rust", code, !reused.is_empty())?;
        Self::result(results, "lint-ecs", code && compiler, !reused.is_empty())?;
        Self::result(
            results,
            "website",
            website,
            outputs["reuse_website"]
                .as_str()
                .is_some_and(|value| !value.is_empty()),
        )?;
        Self::result(
            results,
            "dx-macos",
            distribution && (macos || ios || tooling),
            false,
        )?;
        Self::result(results, "build-mac", distribution && macos, false)?;
        Self::result(results, "ios-build", ios, false)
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
