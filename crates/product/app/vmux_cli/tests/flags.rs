use assert_cmd::Command;
use predicates::str::contains;
use serde_json::{Value, json};

fn setup_workspace(root: &std::path::Path) {
    std::fs::write(root.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
    let feat_dir = root.join("crates/product/feature/vmux_demo/src");
    std::fs::create_dir_all(&feat_dir).unwrap();
    std::fs::write(
        feat_dir.join("vmux.ron"),
        r#"(
            name: "demo",
            flags: [
                (
                    key: "demo.parent",
                    default: false,
                    owner: "demo-team",
                    description: "Parent release flag",
                ),
                (
                    key: "demo.child",
                    class: Experiment,
                    default: true,
                    owner: "demo-team",
                    description: "Child flag requiring parent",
                    requires: ["demo.parent"],
                ),
                (
                    key: "demo.killswitch",
                    class: Operational,
                    default: true,
                    owner: "ops",
                    description: "Operational kill switch",
                ),
                (
                    key: "demo.limit",
                    class: Config,
                    default: 10,
                    owner: "demo-team",
                    description: "Maximum items",
                ),
                (
                    key: "demo.channel",
                    class: Config,
                    default: "stable",
                    owner: "demo-team",
                    description: "Release channel",
                ),
            ],
        )"#,
    )
    .unwrap();
}

#[test]
fn flags_list_outputs_catalog_table_and_json_with_env_precedence() {
    let data = vmux_test::TestTempDir::new("vmux-cli-flags").unwrap();
    let workspace = vmux_test::TestTempDir::new("vmux-cli-flags").unwrap();
    setup_workspace(workspace.path());

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "flags-test")
        .env_remove("VMUX_FLAG")
        .args([
            "flags",
            "list",
            "--root",
            workspace.path().to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(contains("demo.parent"))
        .stdout(contains("demo.child"))
        .stdout(contains("Parent release flag"))
        .stdout(contains("default"));

    let output = Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "flags-test")
        .env_remove("VMUX_FLAG")
        .args([
            "flags",
            "list",
            "--json",
            "--root",
            workspace.path().to_str().unwrap(),
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let rows: Vec<Value> = serde_json::from_slice(&output).unwrap();
    assert_eq!(rows.len(), 5);
    let child = rows.iter().find(|r| r["key"] == "demo.child").unwrap();
    assert_eq!(child["kind"], "experiment");
    assert_eq!(child["source"], "default");
    assert_eq!(child["enabled"], false);
    assert_eq!(child["owner"], "demo-team");
    assert_eq!(child["description"], "Child flag requiring parent");

    let env_output = Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "flags-test")
        .env("VMUX_FLAG", "demo.parent=on,demo.killswitch=off")
        .args([
            "flags",
            "list",
            "--json",
            "--root",
            workspace.path().to_str().unwrap(),
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let env_rows: Vec<Value> = serde_json::from_slice(&env_output).unwrap();
    let parent = env_rows.iter().find(|r| r["key"] == "demo.parent").unwrap();
    assert_eq!(parent["source"], "env");
    assert_eq!(parent["enabled"], true);
    let child = env_rows.iter().find(|r| r["key"] == "demo.child").unwrap();
    assert_eq!(child["source"], "default");
    assert_eq!(child["enabled"], true);
    let ks = env_rows
        .iter()
        .find(|r| r["key"] == "demo.killswitch")
        .unwrap();
    assert_eq!(ks["kind"], "kill_switch");
    assert_eq!(ks["source"], "env");
    assert_eq!(ks["enabled"], false);
}

#[test]
fn flags_set_unset_reset_persist_untagged_json_validate_types_and_respect_env_precedence() {
    let data = vmux_test::TestTempDir::new("vmux-cli-flags").unwrap();
    let workspace = vmux_test::TestTempDir::new("vmux-cli-flags").unwrap();
    setup_workspace(workspace.path());
    let root_arg = workspace.path().to_str().unwrap();

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "set", "demo.parent", "true", "--root", root_arg])
        .assert()
        .success()
        .stdout(contains("demo.parent = true (source: local)"));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "set", "demo.limit", "42", "--root", root_arg])
        .assert()
        .success()
        .stdout(contains("demo.limit = 42 (source: local)"));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "set", "demo.channel", "canary", "--root", root_arg])
        .assert()
        .success()
        .stdout(contains("demo.channel = canary (source: local)"));

    let override_file = data.path().join("profiles/alpha/flag_overrides.json");
    assert!(override_file.is_file());
    let stored: Value =
        serde_json::from_str(&std::fs::read_to_string(&override_file).unwrap()).unwrap();
    assert_eq!(
        stored,
        json!({
            "demo.parent": true,
            "demo.limit": 42,
            "demo.channel": "canary",
        })
    );

    let listed = Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "list", "--json", "--root", root_arg])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let rows: Vec<Value> = serde_json::from_slice(&listed).unwrap();
    let parent = rows.iter().find(|r| r["key"] == "demo.parent").unwrap();
    assert_eq!(parent["source"], "local");
    assert_eq!(parent["enabled"], true);
    let limit = rows.iter().find(|r| r["key"] == "demo.limit").unwrap();
    assert_eq!(limit["source"], "local");
    assert_eq!(limit["value"], 42);
    let channel = rows.iter().find(|r| r["key"] == "demo.channel").unwrap();
    assert_eq!(channel["source"], "local");
    assert_eq!(channel["value"], "canary");
    let child = rows.iter().find(|r| r["key"] == "demo.child").unwrap();
    assert_eq!(child["enabled"], true);

    let beta_listed = Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "beta")
        .env_remove("VMUX_FLAG")
        .args(["flags", "list", "--json", "--root", root_arg])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let beta_rows: Vec<Value> = serde_json::from_slice(&beta_listed).unwrap();
    let beta_parent = beta_rows
        .iter()
        .find(|r| r["key"] == "demo.parent")
        .unwrap();
    assert_eq!(beta_parent["source"], "default");
    assert_eq!(beta_parent["enabled"], false);

    let env_over_local = Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env("VMUX_FLAG", "demo.parent=off")
        .args(["flags", "list", "--json", "--root", root_arg])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let env_rows: Vec<Value> = serde_json::from_slice(&env_over_local).unwrap();
    let env_parent = env_rows.iter().find(|r| r["key"] == "demo.parent").unwrap();
    assert_eq!(env_parent["source"], "env");
    assert_eq!(env_parent["enabled"], false);

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "set", "demo.parent", "false", "--root", root_arg])
        .assert()
        .success()
        .stdout(contains("demo.parent = false (source: local)"));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "unset", "demo.parent", "--root", root_arg])
        .assert()
        .success()
        .stdout(contains("demo.parent = false (source: default)"));

    let after_unset: Value =
        serde_json::from_str(&std::fs::read_to_string(&override_file).unwrap()).unwrap();
    assert_eq!(
        after_unset,
        json!({
            "demo.limit": 42,
            "demo.channel": "canary",
        })
    );

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "reset", "demo.limit", "--root", root_arg])
        .assert()
        .success()
        .stdout(contains("demo.limit = 10 (source: default)"));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .env_remove("VMUX_FLAG")
        .args(["flags", "reset", "--root", root_arg])
        .assert()
        .success()
        .stdout(contains("Reset 1 local feature flag override(s)."));

    let after_reset_all: Value =
        serde_json::from_str(&std::fs::read_to_string(&override_file).unwrap()).unwrap();
    assert_eq!(after_reset_all, json!({}));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .args(["flags", "set", "demo.parent", "42", "--root", root_arg])
        .assert()
        .failure()
        .stderr(contains("type mismatch"));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .args(["flags", "set", "demo.limit", "true", "--root", root_arg])
        .assert()
        .failure()
        .stderr(contains("type mismatch"));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .args(["flags", "set", "Bad.Key", "on", "--root", root_arg])
        .assert()
        .failure()
        .stderr(contains("invalid feature flag key"));

    Command::cargo_bin("vmux")
        .unwrap()
        .env("VMUX_DATA_DIR", data.path())
        .env("VMUX_PROFILE", "alpha")
        .args(["flags", "set", "does.not.exist", "on", "--root", root_arg])
        .assert()
        .failure()
        .stderr(contains("unknown feature flag"));
}
