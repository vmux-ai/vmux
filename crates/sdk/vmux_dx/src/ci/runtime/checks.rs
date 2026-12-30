use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::num::ParseIntError;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::Order;

use super::{EnvText, Stage};
use crate::Settings;

mod discovery;
mod reuse;
mod settlement;

pub(super) struct CiChecksPlugin;

impl bevy_app::Plugin for CiChecksPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            discovery::DiscoveryPlugin,
            reuse::ReusePlugin,
            settlement::SettlementPlugin,
        ))
        .configure_sets(
            Update,
            (CheckStep::Discover, CheckStep::Reuse, CheckStep::Settle)
                .chain()
                .in_set(Stage::Step),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CheckStep {
    Discover,
    Reuse,
    Settle,
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct MatrixRow {
    pub(super) key: String,
    pub(super) name: String,
    cache: String,
    dependencies: String,
    native: String,
    claim: String,
    reuse: String,
}
#[derive(Serialize, Deserialize, Default)]
pub(super) struct Matrix {
    pub(super) include: Vec<MatrixRow>,
}
#[derive(Component)]
pub(super) struct Profile {
    pub(super) key: String,
    pub(super) name: String,
    pub(super) paths: Vec<String>,
    pub(super) scope: String,
    pub(super) enabled: bool,
    matrix: Option<(String, String, String)>,
}
#[derive(Component, Default)]
pub(super) struct Evidence {
    pub(super) claim: String,
    pub(super) reuse: String,
    pub(super) settled: bool,
}
#[derive(Component)]
pub(super) struct ProfileOwner(pub(super) Entity);
#[derive(Component)]
#[require(Phase)]
pub(super) struct Checks {
    pub(super) base: String,
    pub(super) tree: String,
    pub(super) repository: String,
    pub(super) branch: String,
    pub(super) number: u64,
    pub(super) run_id: u64,
    pub(super) eligible: bool,
    pub(super) cursor: u32,
    pub(super) current: Option<u64>,
    pub(super) attempt: Option<u64>,
}
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Tree,
    Runs,
    Candidate,
    Jobs,
    Artifacts,
    Emit,
    Printed,
}
#[derive(Component)]
pub(super) struct Candidate {
    pub(super) id: u64,
    pub(super) attempt: u64,
}
#[derive(Component)]
pub(super) struct CandidateOwner(pub(super) Entity);

impl TryFrom<&Settings> for Checks {
    type Error = String;

    fn try_from(settings: &Settings) -> Result<Self, String> {
        let base = settings
            .0
            .get("VMUX_CHECK_BASE")
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let tree = settings
            .0
            .get("VMUX_CHECK_TREE")
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let repository = EnvText::try_from((&settings.0, "GITHUB_REPOSITORY"))?.0;
        let branch = settings
            .0
            .get("VMUX_CHECK_BRANCH")
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_owned();
        let number = settings
            .0
            .get("VMUX_CHECK_PR")
            .and_then(OsStr::to_str)
            .unwrap_or("0")
            .parse::<u64>()
            .map_err(|error| error.to_string())?;
        let run_id = EnvText::try_from((&settings.0, "GITHUB_RUN_ID"))?
            .0
            .parse()
            .map_err(|error: ParseIntError| error.to_string())?;
        let source_repository = settings
            .0
            .get("VMUX_CHECK_HEAD_REPOSITORY")
            .and_then(OsStr::to_str)
            .unwrap_or("");
        let eligible = settings.0.get("GITHUB_EVENT_NAME") == Some(OsStr::new("pull_request"))
            && source_repository == repository
            && settings.0.get("VMUX_CHECK_RELEASE") != Some(OsStr::new("true"));
        if eligible
            && (!CheckSha::from(base.as_str()).0
                || !CheckSha::from(tree.as_str()).0
                || number == 0
                || branch.is_empty())
        {
            return Err("Invalid CI check provenance".into());
        }
        Ok(Self {
            base,
            tree,
            repository,
            branch,
            number,
            run_id,
            eligible,
            cursor: 0,
            current: None,
            attempt: None,
        })
    }
}

pub(super) struct CheckSha(pub(super) bool);

impl From<&str> for CheckSha {
    fn from(value: &str) -> Self {
        Self(value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
}

impl From<&[(&Profile, &ProfileOwner, &Evidence, &Order)]> for Matrix {
    fn from(profiles: &[(&Profile, &ProfileOwner, &Evidence, &Order)]) -> Self {
        let mut matrix = Self::default();
        for (profile, _, evidence, _) in profiles {
            if !profile.enabled {
                continue;
            }
            if let Some((cache, dependencies, native)) = &profile.matrix {
                matrix.include.push(MatrixRow {
                    key: profile.key.clone(),
                    name: profile.name.clone(),
                    cache: cache.clone(),
                    dependencies: dependencies.clone(),
                    native: native.clone(),
                    claim: evidence.claim.clone(),
                    reuse: evidence.reuse.clone(),
                });
            }
        }
        matrix
    }
}

pub(super) struct CheckProfiles(pub(super) Vec<Profile>);

impl TryFrom<&Settings> for CheckProfiles {
    type Error = String;

    fn try_from(settings: &Settings) -> Result<Self, Self::Error> {
        let inputs = match settings
            .0
            .get("VMUX_CHECK_INPUTS")
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
        {
            Some(value) => serde_json::from_str(value).map_err(|error| error.to_string())?,
            None => BTreeMap::new(),
        };
        let lint = format!(
            "{};compiler={}",
            settings
                .0
                .get("VMUX_LINT_SCOPE")
                .and_then(OsStr::to_str)
                .unwrap_or(""),
            settings.0.get("VMUX_COMPILER_REQUIRED") == Some(OsStr::new("true"))
        );
        let rust = format!(
            "{};records={}",
            settings
                .0
                .get("VMUX_TEST_SCOPE")
                .and_then(OsStr::to_str)
                .unwrap_or(""),
            settings.0.get("VMUX_RECORDS") == Some(OsStr::new("true"))
        );
        let features = format!(
            "daemon,mcp,account-local,jobs;legacy={}",
            settings.0.get("VMUX_LEGACY_DESKTOP") == Some(OsStr::new("true"))
        );
        let (sdk_key, sdk_name) = super::sdk::Sdk::PROFILE;
        let specs = [
            ("lint", "Lint", "VMUX_COMPILER_REQUIRED", lint),
            ("test-rust", "Test Rust", "VMUX_RUST_REQUIRED", rust),
            (
                "test-desktop",
                "Test Desktop",
                "VMUX_DESKTOP_REQUIRED",
                "desktop-defaults".into(),
            ),
            (
                "test-features",
                "Test Features",
                "VMUX_FEATURES_REQUIRED",
                features,
            ),
            (
                "test-ecs",
                "Test ECS Composition",
                "VMUX_CODE_REQUIRED",
                "ownership+conventions".into(),
            ),
            (
                "test-tooling",
                "Test Tooling",
                "VMUX_TOOLING_REQUIRED",
                "dx+cli".into(),
            ),
            ("website", "Build Web", "", "website-release".into()),
            (sdk_key, sdk_name, "VMUX_SDK_REQUIRED", sdk_key.to_string()),
        ];
        let mut profiles = Vec::with_capacity(specs.len());
        for (key, name, flag, scope) in specs {
            profiles.push(Profile::from((settings, &inputs, key, name, flag, scope)));
        }
        for profile in &profiles {
            if profile.paths.len() > 4096
                || profile.scope.len() > 65536
                || profile
                    .paths
                    .iter()
                    .any(|path| path.is_empty() || path.len() > 4096)
            {
                return Err("CI profile exceeds input bounds".into());
            }
        }
        Ok(Self(profiles))
    }
}

impl
    From<(
        &Settings,
        &BTreeMap<String, Vec<String>>,
        &str,
        &str,
        &str,
        String,
    )> for Profile
{
    fn from(
        (settings, inputs, key, name, flag, scope): (
            &Settings,
            &BTreeMap<String, Vec<String>>,
            &str,
            &str,
            &str,
            String,
        ),
    ) -> Self {
        let mut execution = BTreeMap::new();
        for (name, env_key) in [
            ("os", "RUNNER_OS"),
            ("arch", "RUNNER_ARCH"),
            ("image", "ImageVersion"),
            ("flags", "RUSTFLAGS"),
            ("encoded", "CARGO_ENCODED_RUSTFLAGS"),
        ] {
            execution.insert(
                name,
                settings
                    .0
                    .get(env_key)
                    .and_then(OsStr::to_str)
                    .unwrap_or(""),
            );
        }
        let matrix = match key {
            "test-rust" => Some(("test", "test", "true")),
            "test-framework" => Some(("framework", "test", "true")),
            "test-desktop" => Some(("desktop", "test", "true")),
            "test-features" => Some(("headless", "test", "true")),
            "test-ecs" => Some(("ecs", "lint", "false")),
            "test-tooling" => Some(("tooling", "lint", "false")),
            _ => None,
        };
        Self {
            key: key.into(),
            name: name.into(),
            paths: ResolvedProfilePaths::from((settings, inputs, key)).0,
            scope: format!(
                "{};{scope}",
                serde_json::to_string(&execution).unwrap_or_else(|_| "{}".into())
            ),
            enabled: key == "website"
                || settings.0.get("VMUX_CODE_REQUIRED") == Some(OsStr::new("true"))
                    && settings.0.get(flag) == Some(OsStr::new("true")),
            matrix: matrix.map(|(cache, dependencies, native)| {
                (cache.into(), dependencies.into(), native.into())
            }),
        }
    }
}

const SHARED_PROFILE_PATHS: &[&str] = &[
    ".github/**",
    ".cargo/**",
    ".gitattributes",
    ".env",
    ".env.*",
    "**/ecs-policy.ron",
    "architecture.ron",
    "cef/**",
    "packaging/**",
    "scripts/**",
    "Cargo.*",
    "rust-toolchain.toml",
    "tool-versions.env",
];

struct ResolvedProfilePaths(Vec<String>);

impl From<(&Settings, &BTreeMap<String, Vec<String>>, &str)> for ResolvedProfilePaths {
    fn from((settings, inputs, key): (&Settings, &BTreeMap<String, Vec<String>>, &str)) -> Self {
        let key = if key == "test-framework" {
            "test-sdk"
        } else {
            key
        };
        let mut paths: Vec<String> = SHARED_PROFILE_PATHS.iter().map(|p| (*p).into()).collect();
        if matches!(key, "lint" | "test-ecs") {
            paths
                .extend(["crates/**", "patches/**", "examples/**", "website/**"].map(String::from));
            if key == "test-ecs" {
                paths.extend([
                    "docs/architecture.md".into(),
                    "docs/dx/architecture.md".into(),
                ]);
            }
            return Self(paths);
        }
        if key != "website" {
            match inputs.get(key) {
                Some(values) => paths.extend(values.iter().cloned()),
                None => paths.extend(["crates/**".into(), "patches/**".into()]),
            }
        }
        if key == "test-rust" && settings.0.get("VMUX_RECORDS") == Some(OsStr::new("true")) {
            match inputs.get("records") {
                Some(values) => paths.extend(values.iter().cloned()),
                None => paths.extend(["crates/**".into(), "patches/**".into()]),
            }
        }
        if matches!(key, "test-sdk" | "website") {
            let root = settings
                .0
                .get("GITHUB_WORKSPACE")
                .map(PathBuf::from)
                .or_else(|| env::current_dir().ok());
            let bootstrap = root
                .and_then(|dir| crate::project_config::DxProjectConfig::try_from(&dir).ok())
                .map(|config| config.workspace.bootstrap_crates)
                .unwrap_or_default();
            if bootstrap.is_empty() {
                paths.push("crates/sdk/**".into());
            } else {
                for dir in bootstrap {
                    paths.push(format!("{}/**", dir.trim_end_matches('/')));
                }
            }
            if key == "test-sdk" {
                paths.push("examples/**".into());
            } else {
                paths.extend(["website/**".into(), "docs/**".into()]);
            }
        }
        Self(paths)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use crate::ci::runtime::tests::Fixture;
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
                fixture.environment.set(key, value);
            }
            fixture
                .environment
                .set("VMUX_CHECK_INPUTS", r#"{"test-rust":["crates/leaf/**"]}"#);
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
        runs.fixture.environment.set(
            "VMUX_CHECK_TREE",
            runs.fixture.git(&["rev-parse", "HEAD^{tree}"]),
        );
        assert_eq!(runs.plan()["reuse_test_rust"], "");
        runs.fixture.environment.set(
            "VMUX_CHECK_INPUTS",
            r#"{"test-rust":["crates/leaf/**"],"records":[]}"#,
        );
        let empty = runs.plan()["check_test_rust"].clone();
        runs.fixture.write("crates/ecs/lib.rs", "changed again");
        runs.fixture.commit();
        runs.fixture.environment.set(
            "VMUX_CHECK_TREE",
            runs.fixture.git(&["rev-parse", "HEAD^{tree}"]),
        );
        assert_eq!(empty, runs.plan()["check_test_rust"]);
        assert_eq!(
            runs.fixture
                .environment
                .get("VMUX_CHECK_BASE")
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
        fixture.environment.set("VMUX_CI_DISTRIBUTION", "false");
        fixture
            .environment
            .set("VMUX_CI_RESULTS", results.to_string());
        fixture.run("checks-gate", &[]).unwrap();
        results["changes"]["outputs"]
            .as_object_mut()
            .unwrap()
            .remove("reuse_lint");
        fixture
            .environment
            .set("VMUX_CI_RESULTS", results.to_string());
        fixture.run("checks-gate", &[]).unwrap();
        results["changes"]["outputs"]["reuse_lint"] = json!(42);
        fixture
            .environment
            .set("VMUX_CI_RESULTS", results.to_string());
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
                .set("VMUX_CI_RESULTS", results.to_string());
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
                .set("VMUX_CI_RESULTS", results.to_string());
            assert!(fixture.run("checks-gate", &[]).is_err());
        }
        outputs["tests"] = json!(matrix.to_string());
        outputs["reuse_lint"] = json!("99");
        results["changes"]["outputs"] = outputs.clone();
        results["lint-rust"]["result"] = json!("skipped");
        results["lint-ecs"]["result"] = json!("skipped");
        fixture
            .environment
            .set("VMUX_CI_RESULTS", results.to_string());
        fixture.run("checks-gate", &[]).unwrap();
        results["lint-ecs"]["result"] = json!("success");
        fixture
            .environment
            .set("VMUX_CI_RESULTS", results.to_string());
        assert!(fixture.run("checks-gate", &[]).is_err());
    }

    #[test]
    fn framework_selection_requires_one_complete_validation_job() {
        let mut runs = Runs::new();
        runs.fixture.environment.set("VMUX_SDK_REQUIRED", "true");
        runs.fixture
            .environment
            .set("VMUX_TOOLING_REQUIRED", "true");
        let outputs = runs.plan();
        let matrix: Value = serde_json::from_str(&outputs["tests"]).unwrap();
        let mut sdk = BTreeSet::new();
        for row in matrix["include"].as_array().unwrap() {
            if matches!(row["key"].as_str(), Some("test-framework" | "test-tooling")) {
                sdk.insert(row["key"].as_str().unwrap().to_owned());
                runs.fixture
                    .environment
                    .set("VMUX_CHECK_NAME", row["claim"].as_str().unwrap());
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
            .set("VMUX_CI_DISTRIBUTION", "false");
        runs.fixture
            .environment
            .set("VMUX_CI_RESULTS", results.to_string());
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
            selected["test_count"] =
                json!(incomplete["include"].as_array().unwrap().len().to_string());
            results["changes"]["outputs"] = selected.clone();
            runs.fixture
                .environment
                .set("VMUX_CI_RESULTS", results.to_string());
            assert!(runs.fixture.run("checks-gate", &[]).is_err());
        }
    }
}
