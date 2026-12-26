use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliOutcome};

use super::i18n::I18nAuditReport;
use super::{
    CheckExecuted, CheckFormat, CheckGate, CheckJsonReport, CheckPlugin, CheckReportOutput,
    CheckScope, CheckWorkspaceRequest, GateDiagnostics, GateKind, GateStatus,
};

fn git(root: &std::path::Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Vmux Test")
        .env("GIT_AUTHOR_EMAIL", "test@vmux.ai")
        .env("GIT_COMMITTER_NAME", "Vmux Test")
        .env("GIT_COMMITTER_EMAIL", "test@vmux.ai")
        .output()
        .expect("git command should spawn");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn check_scopes_changed_crates_and_reports_gates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();

    std::fs::create_dir_all(root.join("crates/alpha/src")).unwrap();
    std::fs::create_dir_all(root.join("crates/beta/src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/alpha/Cargo.toml"),
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/alpha/src/lib.rs"),
        "pub fn a() -> u32 { 1 }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/beta/Cargo.toml"),
        "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/beta/src/lib.rs"),
        "pub fn b() -> u32 { 2 }\n",
    )
    .unwrap();

    let lock = Command::new("cargo")
        .args(["generate-lockfile"])
        .current_dir(&root)
        .output()
        .expect("cargo generate-lockfile");
    assert!(lock.status.success());

    git(&root, &["init", "-b", "main"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "init"]);
    git(&root, &["checkout", "-b", "feature/alpha-edit"]);
    std::fs::write(
        root.join("crates/alpha/src/lib.rs"),
        "pub fn a() -> u32 { 42 }\n",
    )
    .unwrap();
    git(&root, &["add", "crates/alpha/src/lib.rs"]);
    git(&root, &["commit", "-m", "touch alpha"]);

    let mut app = App::new();
    app.add_plugins(CheckPlugin);
    let entity = app
        .world_mut()
        .spawn((
            CheckFormat {
                json: true,
                mode: "workspace",
            },
            CheckWorkspaceRequest {
                root: root.clone(),
                scope_all: false,
                json: true,
                base_ref: "main".into(),
            },
            CheckExecuted,
        ))
        .id();
    app.update();

    let scope = app
        .world()
        .get::<CheckScope>(entity)
        .expect("scope resolved")
        .clone();
    assert!(!scope.full_workspace);
    assert_eq!(scope.lint_packages, vec!["alpha"]);
    assert_eq!(scope.test_packages, vec!["alpha"]);
    assert!(
        scope
            .changed_files
            .iter()
            .any(|path| path == "crates/alpha/src/lib.rs")
    );

    let mut gate_query = app
        .world_mut()
        .query_filtered::<(&ChildOf, &GateKind, &GateStatus), With<CheckGate>>();
    let planned_kinds: Vec<GateKind> = gate_query
        .iter(app.world())
        .filter(|(parent, _, _)| parent.parent() == entity)
        .map(|(_, kind, _)| *kind)
        .collect();
    assert_eq!(planned_kinds.len(), 7);
    assert!(planned_kinds.contains(&GateKind::Fmt));
    assert!(planned_kinds.contains(&GateKind::Test));
    assert!(planned_kinds.contains(&GateKind::Clippy));
    assert!(planned_kinds.contains(&GateKind::EcsLint));
    assert!(planned_kinds.contains(&GateKind::Conventions));
    assert!(planned_kinds.contains(&GateKind::Policy));
    assert!(planned_kinds.contains(&GateKind::I18n));

    let output = app
        .world()
        .get::<CheckReportOutput>(entity)
        .expect("json report rendered");
    let parsed: CheckJsonReport = serde_json::from_str(&output.0).expect("valid JSON report");
    assert!(parsed.ok);
    assert_eq!(parsed.mode, "workspace");
    assert_eq!(parsed.scope.lint_packages, vec!["alpha"]);
    assert_eq!(parsed.gates.len(), 7);
    assert_eq!(
        app.world().get::<CliOutcome>(entity).expect("cli result").0,
        Ok(0)
    );

    let mut fail_app = App::new();
    fail_app.add_plugins(CheckPlugin);
    let fail_entity = fail_app
        .world_mut()
        .spawn((
            CheckFormat {
                json: true,
                mode: "workspace",
            },
            CheckScope {
                full_workspace: false,
                base_ref: "main".into(),
                changed_files: vec!["crates/alpha/src/lib.rs".into()],
                test_packages: vec!["alpha".into()],
                lint_packages: vec!["alpha".into()],
            },
            CheckExecuted,
        ))
        .id();
    fail_app.world_mut().spawn((
        CheckGate,
        ChildOf(fail_entity),
        vmux_ecs::Order(0),
        GateKind::Clippy,
        GateStatus::Failed,
        GateDiagnostics {
            summary: "clippy failed".into(),
            duration_ms: 12,
            details: vec!["warning: unused variable".into()],
        },
    ));
    fail_app.update();
    let fail_output = fail_app
        .world()
        .get::<CheckReportOutput>(fail_entity)
        .expect("failed json report");
    let fail_report: CheckJsonReport = serde_json::from_str(&fail_output.0).unwrap();
    assert!(!fail_report.ok);
    assert_eq!(fail_report.gates[0].status, GateStatus::Failed);
    assert_eq!(
        fail_app.world().get::<CliOutcome>(fail_entity).unwrap().0,
        Ok(1)
    );
}

#[test]
fn check_i18n_flags_missing_keys_and_variable_mismatches() {
    let dir = tempfile::tempdir().unwrap();
    let locales = dir.path().join("locales");
    std::fs::create_dir_all(&locales).unwrap();

    std::fs::write(
        locales.join("en-US.ftl"),
        "app-title = Vmux\n\
         item-count = { $count } items for { $user }\n\
         price-note = Budget under $2,000 today\n\
         plural-items = { $count ->\n\
             [one] { $count } item\n\
            *[other] { $count } items\n\
         }\n",
    )
    .unwrap();
    std::fs::write(
        locales.join("fr.ftl"),
        "app-title = Vmux\n\
         item-count = { $count } éléments pour { $user }\n\
         price-note = Budget sous 2 000 $\n\
         plural-items = { $count ->\n\
             [one] { $count } élément\n\
            *[other] { $count } éléments\n\
         }\n",
    )
    .unwrap();

    let clean = I18nAuditReport::try_from(locales.as_path()).unwrap();
    assert!(clean.ok, "unexpected diagnostics: {:?}", clean.diagnostics);
    assert_eq!(clean.catalogs.len(), 1);
    assert_eq!(clean.catalogs[0].locales_checked, 2);

    std::fs::write(
        locales.join("ja.ftl"),
        "app-title = Vmux\n\
         item-count = { $total } 件\n\
         extra-only = 余分なキー\n\
         plural-items = { $count } 件\n",
    )
    .unwrap();

    let report = I18nAuditReport::try_from(locales.as_path()).unwrap();
    assert!(!report.ok);
    let ja = report.catalogs[0]
        .issues
        .iter()
        .find(|issue| issue.locale == "ja")
        .expect("ja issue recorded");
    assert_eq!(ja.missing_keys, vec!["price-note"]);
    assert_eq!(ja.extra_keys, vec!["extra-only"]);
    assert_eq!(ja.variable_mismatches.len(), 1);
    assert_eq!(ja.variable_mismatches[0].key, "item-count");
    assert_eq!(ja.variable_mismatches[0].expected, vec!["count", "user"]);
    assert_eq!(ja.variable_mismatches[0].actual, vec!["total"]);

    let mut app = App::new();
    app.add_plugins(CheckPlugin);
    let entity = app
        .world_mut()
        .spawn(CliInvocation {
            command: "dx.check.i18n".into(),
            arguments: BTreeMap::from([
                ("root".into(), vec![locales.as_os_str().to_os_string()]),
                ("json".into(), vec!["true".into()]),
            ]),
        })
        .id();
    app.update();

    assert_eq!(app.world().get::<CliOutcome>(entity).unwrap().0, Ok(1));
    let rendered = &app.world().get::<CheckReportOutput>(entity).unwrap().0;
    let parsed: CheckJsonReport = serde_json::from_str(rendered).unwrap();
    assert!(!parsed.ok);
    assert_eq!(parsed.mode, "i18n");
    assert_eq!(parsed.gates.len(), 1);
    assert_eq!(parsed.gates[0].gate, GateKind::I18n);
    assert_eq!(parsed.gates[0].status, GateStatus::Failed);
    assert!(
        parsed.gates[0]
            .details
            .iter()
            .any(|line| line.contains("missing key `price-note`"))
    );
    assert!(
        parsed.gates[0]
            .details
            .iter()
            .any(|line| line.contains("variable mismatch on `item-count`"))
    );

    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let repo_i18n = I18nAuditReport::try_from(repo_root.as_path()).unwrap();
    assert!(
        repo_i18n.catalogs.len() >= 2,
        "expected both vmux_i18n and website locale catalogs"
    );
    assert!(
        repo_i18n
            .catalogs
            .iter()
            .all(|catalog| catalog.locales_checked == 15)
    );
}

#[test]
fn check_spec_and_i18n_flag_violations() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let valid_spec = root.join("valid-spec.md");
    std::fs::write(
        &valid_spec,
        "## 0. User Impact\n\
         | Capability | Before | After | Entry Point | Proof |\n\
         | :--- | :--- | :--- | :--- | :--- |\n\
         | Fast spec checks | Manual review | One command validates specs | `vmux check spec` | `check_spec_and_i18n_flag_violations` |\n\
         \n\
         ## 1. Crates & Dependencies\n\
         ```mermaid\n\
         flowchart LR\n\
           A[\"vmux_alpha (sdk)\"] --> B[\"vmux_beta (sdk)\"]\n\
         ```\n\
         Placement: `crates/sdk/vmux_alpha`, `crates/sdk/vmux_beta`.\n\
         \n\
         ## 2. Plugins & Schedule\n\
         ```mermaid\n\
         flowchart LR\n\
           Parse --> Execute --> Report\n\
         ```\n\
         \n\
         ## 3. ECS Schema\n\
         Pure data components.\n\
         \n\
         ## 4. Contracts\n\
         Typed messages.\n\
         \n\
         ## 5. Lifecycle & Failures\n\
         Explicit error states.\n\
         \n\
         ## 6. Phases\n\
         Phase 1: `vmux_alpha`.\n\
         \n\
         ## 7. Tests & Demo\n\
         `check_spec_and_i18n_flag_violations`.\n\
         \n\
         ## 8. Decisions & Non-Goals\n\
         Decided: pure data ECS.\n\
         \n\
         ## Acceptance Criteria\n\
         - Passes `vmux check spec`.\n",
    )
    .expect("write valid spec");

    let clean = super::spec::SpecAuditReport::try_from(valid_spec.as_path()).expect("read valid");
    assert!(clean.ok, "unexpected violations: {:?}", clean.violations);
    assert_eq!(clean.mermaid_graphs_checked, 2);
    assert!(clean.crate_names_checked.contains(&"vmux_alpha".to_owned()));
    assert!(clean.crate_names_checked.contains(&"vmux_beta".to_owned()));

    let broken_spec = root.join("broken-spec.md");
    std::fs::write(
        &broken_spec,
        "## 0. User Impact\n\
         Adds a `SystemParam` with `Query<&Foo>`, `ResMut<Bar>`, `#[derive(Component)]`, and `impl Plugin`.\n\
         \n\
         ## 1. Crates & Dependencies\n\
         ```mermaid\n\
         flowchart LR\n\
           A[\"vmux_bad_name (sdk)\"] --> B[\"vmux_beta (sdk)\"]\n\
           B --> A\n\
         ```\n\
         Placement: `crates/sdk/vmux_bad_name`.\n",
    )
    .expect("write broken spec");

    let broken =
        super::spec::SpecAuditReport::try_from(broken_spec.as_path()).expect("read broken");
    assert!(!broken.ok);
    assert!(
        broken
            .violations
            .iter()
            .any(|v| v.rule == super::spec::SpecRuleKind::MissingSection
                && v.message.contains("Acceptance Criteria"))
    );
    assert!(
        broken
            .violations
            .iter()
            .any(|v| v.rule == super::spec::SpecRuleKind::MissingSection
                && v.message.contains("8. Decisions & Non-Goals"))
    );
    assert!(
        broken
            .violations
            .iter()
            .any(|v| v.rule == super::spec::SpecRuleKind::CrateName
                && v.message.contains("vmux_bad_name"))
    );
    assert!(broken.violations.iter().any(
        |v| v.rule == super::spec::SpecRuleKind::DagCycle && v.message.contains("A -> B -> A")
    ));
    for jargon in ["SystemParam", "Query<", "ResMut", "#[derive", "impl Plugin"] {
        assert!(
            broken
                .violations
                .iter()
                .any(|v| v.rule == super::spec::SpecRuleKind::UserImpactJargon
                    && v.message.contains(jargon)),
            "expected Section 0 jargon `{jargon}` to be flagged: {:?}",
            broken.violations
        );
    }

    let locales = root.join("locales");
    std::fs::create_dir_all(&locales).expect("locales dir");
    std::fs::write(locales.join("en-US.ftl"), "hello = Hello { $name }\n").expect("en-US");
    std::fs::write(locales.join("de.ftl"), "hello = Hallo { $user }\n").expect("de");

    let mut app = App::new();
    app.add_plugins(CheckPlugin);
    let spec_ok_entity = app
        .world_mut()
        .spawn(CliInvocation {
            command: "dx.check.spec".into(),
            arguments: BTreeMap::from([
                ("root".into(), vec![root.as_os_str().to_os_string()]),
                ("file".into(), vec!["valid-spec.md".into()]),
                ("json".into(), vec!["true".into()]),
            ]),
        })
        .id();
    let spec_fail_entity = app
        .world_mut()
        .spawn(CliInvocation {
            command: "dx.check.spec".into(),
            arguments: BTreeMap::from([
                ("root".into(), vec![root.as_os_str().to_os_string()]),
                ("file".into(), vec!["broken-spec.md".into()]),
                ("json".into(), vec!["true".into()]),
            ]),
        })
        .id();
    let i18n_fail_entity = app
        .world_mut()
        .spawn(CliInvocation {
            command: "dx.check.i18n".into(),
            arguments: BTreeMap::from([
                ("root".into(), vec![locales.as_os_str().to_os_string()]),
                ("json".into(), vec!["true".into()]),
            ]),
        })
        .id();
    app.update();

    assert_eq!(
        app.world()
            .get::<CliOutcome>(spec_ok_entity)
            .expect("ok result")
            .0,
        Ok(0)
    );
    assert_eq!(
        app.world()
            .get::<CliOutcome>(spec_fail_entity)
            .expect("fail result")
            .0,
        Ok(1)
    );
    let spec_report: CheckJsonReport = serde_json::from_str(
        &app.world()
            .get::<CheckReportOutput>(spec_fail_entity)
            .expect("spec json")
            .0,
    )
    .expect("valid spec json");
    assert!(!spec_report.ok);
    assert_eq!(spec_report.mode, "spec");
    assert_eq!(spec_report.gates[0].gate, GateKind::Spec);
    assert_eq!(spec_report.gates[0].status, GateStatus::Failed);

    assert_eq!(
        app.world()
            .get::<CliOutcome>(i18n_fail_entity)
            .expect("i18n result")
            .0,
        Ok(1)
    );
    let i18n_report: CheckJsonReport = serde_json::from_str(
        &app.world()
            .get::<CheckReportOutput>(i18n_fail_entity)
            .expect("i18n json")
            .0,
    )
    .expect("valid i18n json");
    assert!(!i18n_report.ok);
    assert_eq!(i18n_report.gates[0].gate, GateKind::I18n);
}
