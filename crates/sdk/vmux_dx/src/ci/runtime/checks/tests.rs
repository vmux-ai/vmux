use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::ci::runtime::tests::Fixture;
use crate::environment::EnvVar;
#[cfg(test)]
struct Runs {
    fixture: Fixture,
    base: String,
}
#[cfg(test)]
impl Runs {
    fn new() -> Self {
        let mut fixture = Fixture::new();
        fixture.write("crates/leaf/lib.rs", "leaf");
        fixture.write("crates/ecs/lib.rs", "ecs");
        let base = fixture.commit();
        let tree = fixture.git(&["rev-parse", "HEAD^{tree}"]);
        for (key, value) in [
            ("VMUX_CHECK_BASE", base.as_str()),
            ("VMUX_CHECK_TREE", tree.as_str()),
            ("VMUX_CHECK_PR", "42"),
            ("VMUX_CHECK_BRANCH", "feature"),
            ("VMUX_CHECK_HEAD_REPOSITORY", "fixture/repository"),
            ("VMUX_CODE_REQUIRED", "true"),
            ("VMUX_RUST_REQUIRED", "true"),
            ("VMUX_RECORDS", "true"),
        ] {
            fixture
                .environment
                .values
                .insert((key).into(), (value).into());
        }
        fixture.environment.values.insert(
            ("VMUX_CHECK_INPUTS").into(),
            (r#"{"test-rust":["crates/leaf/**"]}"#).into(),
        );
        fixture . mock_gh ("#!/bin/sh\ncase \"$2\" in\n*/ci.yml/runs*) cat api-runs.json ;;\n*jobs*) cat api-jobs.json ;;\n*artifacts*) cat api-artifacts.json ;;\nesac\n") ;
        fixture.json("api-runs.json", &json ! ({ "workflow_runs" : [] }));
        Self { fixture, base }
    }
    fn plan(&self) -> BTreeMap<String, String> {
        Fixture::outputs(&self.fixture.run("checks-plan", &[]).unwrap())
    }
    fn run_record(id: u64) -> Value {
        json ! ({ "id" : id , "event" : "pull_request" , "head_branch" : "feature" , "repository" : { "full_name" : "fixture/repository" } , "head_repository" : { "full_name" : "fixture/repository" } , "path" : ".github/workflows/ci.yml" , "run_attempt" : 1 })
    }
    fn evidence(&self, claim: &str, conclusion: &str) {
        self.fixture.json(
            "api-runs.json",
            &json ! ({ "workflow_runs" : [Self :: run_record (99)] }),
        );
        self . fixture . json ("api-jobs.json" , & json ! ({ "total_count" : 1 , "jobs" : [{ "name" : "Test Rust" , "status" : "completed" , "conclusion" : conclusion , "run_attempt" : 1 }] })) ;
        self . fixture . json ("api-artifacts.json" , & json ! ({ "total_count" : 1 , "artifacts" : [{ "name" : format ! ("{claim}-1") , "expired" : false }] })) ;
    }
}
#[test]
fn records_fallback_invalidates_reuse_and_explicit_empty_inputs_are_preserved() {
    let mut runs = Runs::new();
    let claim = runs.plan()["check_test_rust"].clone();
    runs.evidence(&claim, "success");
    assert_eq!(runs.plan()["reuse_test_rust"], "99");
    runs.fixture.write("crates/ecs/lib.rs", "changed");
    runs.fixture.commit();
    runs.fixture.environment.values.insert(
        ("VMUX_CHECK_TREE").into(),
        (runs.fixture.git(&["rev-parse", "HEAD^{tree}"])).into(),
    );
    assert_eq!(runs.plan()["reuse_test_rust"], "");
    runs.fixture.environment.values.insert(
        ("VMUX_CHECK_INPUTS").into(),
        (r#"{"test-rust":["crates/leaf/**"],"records":[]}"#).into(),
    );
    let empty = runs.plan()["check_test_rust"].clone();
    runs.fixture.write("crates/ecs/lib.rs", "changed again");
    runs.fixture.commit();
    runs.fixture.environment.values.insert(
        ("VMUX_CHECK_TREE").into(),
        (runs.fixture.git(&["rev-parse", "HEAD^{tree}"])).into(),
    );
    assert_eq!(empty, runs.plan()["check_test_rust"]);
    assert_eq!(
        EnvVar::from((&runs.fixture.environment, "VMUX_CHECK_BASE"))
            .0
            .unwrap()
            .to_str()
            .unwrap(),
        runs.base
    );
}
#[test]
fn latest_failed_jobs_wrong_attempts_and_incomplete_api_evidence_force_fresh_checks() {
    let runs = Runs::new();
    let claim = runs.plan()["check_test_rust"].clone();
    runs.evidence(&claim, "failure");
    assert_eq!(runs.plan()["reuse_test_rust"], "");
    runs.evidence(&claim, "success");
    runs . fixture . json ("api-jobs.json" , & json ! ({ "total_count" : 1 , "jobs" : [{ "name" : "Test Rust" , "status" : "completed" , "conclusion" : "success" , "run_attempt" : 2 }] })) ;
    assert_eq!(runs.plan()["reuse_test_rust"], "");
    runs.evidence(&claim, "success");
    runs.fixture.json(
        "api-artifacts.json",
        &json ! ({ "total_count" : 101 , "artifacts" : [] }),
    );
    assert_eq!(runs.plan()["reuse_test_rust"], "");
    let matrix: Value = serde_json::from_str(&runs.plan()["tests"]).unwrap();
    assert_eq!(matrix["include"].as_array().unwrap().len(), 2);
}
#[test]
fn a_later_api_failure_clears_already_granted_reuse() {
    for process_error in [false, true] {
        let mut runs = Runs::new();
        let claim = runs.plan()["check_test_rust"].clone();
        runs.evidence(&claim, "success");
        runs.fixture.json(
            "api-runs.json",
            &json ! ({ "workflow_runs" : [Runs :: run_record (99) , Runs :: run_record (98)] }),
        );
        let failure = if process_error { "exit 1" } else { "echo '{}'" };
        runs . fixture . mock_gh (& format ! ("#!/bin/sh\ncase \"$2\" in\n*/98/jobs*) {failure} ;;\n*/ci.yml/runs*) cat api-runs.json ;;\n*jobs*) cat api-jobs.json ;;\n*artifacts*) cat api-artifacts.json ;;\nesac\n")) ;
        assert_eq!(runs.plan()["reuse_test_rust"], "");
    }
}
#[test]
fn canceling_a_process_keeps_ownership_until_pipes_and_children_drain() {
    let mut runs = Runs::new();
    runs.fixture
        .mock_gh("#!/bin/sh\necho $$ > owned-pid.pending && mv owned-pid.pending owned-pid\nsleep 30 &\nwait\n");
    let (mut app, entity) = runs.fixture.app("checks-plan", &[]);
    let deadline = Instant::now() + Duration::from_secs(5);
    let path = runs.fixture.root().join("owned-pid");
    while !path.exists() {
        app.update();
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(2));
    }
    let pid = fs::read_to_string(path)
        .unwrap()
        .trim()
        .parse::<u32>()
        .unwrap();
    app.world_mut()
        .entity_mut(entity)
        .insert(vmux_ecs::OperationState::Canceled);
    assert!(
        Fixture::await_result(&mut app, entity)
            .unwrap_err()
            .contains("canceled")
    );
    assert!(!crate::platform::SignalAlive::from(pid).0);
}
#[test]
fn the_gate_rejects_failures_duplicates_unknown_suites_and_unneeded_jobs() {
    let mut fixture = Fixture::new();
    let matrix = json ! ({ "include" : [{ "key" : "test-rust" , "name" : "Test Rust" , "cache" : "test" , "dependencies" : "test" , "native" : "true" , "claim" : "" , "reuse" : "99" } , { "key" : "test-ecs" , "name" : "Test ECS Composition" , "cache" : "ecs" , "dependencies" : "lint" , "native" : "false" , "claim" : "" , "reuse" : "" }] });
    let mut outputs = json ! ({ "code" : "true" , "rust" : "true" , "contracts" : "false" , "desktop" : "false" , "headless" : "false" , "legacy_desktop" : "false" , "tooling" : "false" , "website" : "false" , "macos" : "false" , "ios" : "false" , "macos_tooling" : "false" , "tests" : matrix . to_string () , "test_count" : "2" , "reuse_website" : "", "compiler_lints": "true", "reuse_lint": "" });
    let mut results = json ! ({ "plan" : { "result" : "success" } , "changes" : { "result" : "success" , "outputs" : outputs } , "lint" : { "result" : "success" }, "lint-rust": {"result": "success"}, "lint-ecs": {"result": "success"}, "tests" : { "result" : "success" } , "website" : { "result" : "skipped" } , "dx-macos" : { "result" : "skipped" } , "build-mac" : { "result" : "skipped" } , "ios-build" : { "result" : "skipped" } });
    fixture
        .environment
        .values
        .insert(("VMUX_CI_DISTRIBUTION").into(), ("false").into());
    fixture
        .environment
        .values
        .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
    fixture.run("checks-gate", &[]).unwrap();
    results["changes"]["outputs"]
        .as_object_mut()
        .unwrap()
        .remove("reuse_lint");
    fixture
        .environment
        .values
        .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
    fixture.run("checks-gate", &[]).unwrap();
    results["changes"]["outputs"]["reuse_lint"] = json!(42);
    fixture
        .environment
        .values
        .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
    assert!(fixture.run("checks-gate", &[]).is_err());
    results["changes"]["outputs"] = outputs.clone();
    for (name, result) in [
        ("tests", "failure"),
        ("tests", "cancelled"),
        ("tests", "skipped"),
        ("lint", "skipped"),
        ("lint-rust", "failure"),
        ("lint-ecs", "failure"),
        ("lint-ecs", "skipped"),
        ("website", "success"),
    ] {
        let original = results[name]["result"].clone();
        results[name]["result"] = json!(result);
        fixture
            .environment
            .values
            .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
        assert!(fixture.run("checks-gate", &[]).is_err());
        results[name]["result"] = original;
    }
    for key in ["test-rust", "unknown"] {
        let mut changed = matrix.clone();
        changed["include"][1]["key"] = json!(key);
        outputs["tests"] = json!(changed.to_string());
        results["changes"]["outputs"] = outputs.clone();
        fixture
            .environment
            .values
            .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
        assert!(fixture.run("checks-gate", &[]).is_err());
    }
    outputs["tests"] = json!(matrix.to_string());
    outputs["reuse_lint"] = json!("99");
    results["changes"]["outputs"] = outputs.clone();
    results["lint-rust"]["result"] = json!("skipped");
    results["lint-ecs"]["result"] = json!("skipped");
    fixture
        .environment
        .values
        .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
    fixture.run("checks-gate", &[]).unwrap();
    results["lint-ecs"]["result"] = json!("success");
    fixture
        .environment
        .values
        .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
    assert!(fixture.run("checks-gate", &[]).is_err());
}

#[test]
fn framework_selection_requires_one_complete_validation_job() {
    let mut runs = Runs::new();
    runs.fixture
        .environment
        .values
        .insert(("VMUX_SDK_REQUIRED").into(), ("true").into());
    runs.fixture
        .environment
        .values
        .insert(("VMUX_TOOLING_REQUIRED").into(), ("true").into());
    let outputs = runs.plan();
    let matrix: Value = serde_json::from_str(&outputs["tests"]).unwrap();
    let mut sdk = BTreeSet::new();
    for row in matrix["include"].as_array().unwrap() {
        if matches!(row["key"].as_str(), Some("test-framework" | "test-tooling")) {
            sdk.insert(row["key"].as_str().unwrap().to_owned());
            runs.fixture.environment.values.insert(
                ("VMUX_CHECK_NAME").into(),
                (row["claim"].as_str().unwrap()).into(),
            );
            runs.fixture.run("checks-record", &[]).unwrap();
        }
    }
    assert_eq!(
        sdk,
        BTreeSet::from(["test-framework".to_string(), "test-tooling".to_string()])
    );
    let mut selected = json!({"code": "true", "rust": "true", "contracts": "true", "desktop": "false", "headless": "false", "legacy_desktop": "false", "tooling": "true", "website": "false", "macos": "false", "ios": "false", "macos_tooling": "false", "compiler_lints": "true", "reuse_lint": "", "reuse_website": "", "tests": matrix.to_string(), "test_count": matrix["include"].as_array().unwrap().len().to_string()});
    let mut results = json!({"plan": {"result": "success"}, "changes": {"result": "success", "outputs": selected}, "lint": {"result": "success"}, "lint-rust": {"result": "success"}, "lint-ecs": {"result": "success"}, "tests": {"result": "success"}, "website": {"result": "skipped"}, "dx-macos": {"result": "skipped"}, "build-mac": {"result": "skipped"}, "ios-build": {"result": "skipped"}});
    runs.fixture
        .environment
        .values
        .insert(("VMUX_CI_DISTRIBUTION").into(), ("false").into());
    runs.fixture
        .environment
        .values
        .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
    runs.fixture.run("checks-gate", &[]).unwrap();
    for invalid in ["", "test-sdk-host", "test-sdk-lsp", "test-framework"] {
        let mut incomplete = matrix.clone();
        incomplete["include"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["key"] != "test-framework");
        if !invalid.is_empty() {
            let mut row = matrix["include"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["key"] == "test-framework")
                .unwrap()
                .clone();
            row["key"] = json!(invalid);
            incomplete["include"]
                .as_array_mut()
                .unwrap()
                .push(row.clone());
            if invalid == "test-framework" {
                incomplete["include"].as_array_mut().unwrap().push(row);
            }
        }
        selected["tests"] = json!(incomplete.to_string());
        selected["test_count"] = json!(incomplete["include"].as_array().unwrap().len().to_string());
        results["changes"]["outputs"] = selected.clone();
        runs.fixture
            .environment
            .values
            .insert(("VMUX_CI_RESULTS").into(), (results.to_string()).into());
        assert!(runs.fixture.run("checks-gate", &[]).is_err());
    }
}
