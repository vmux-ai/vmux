use std::collections::BTreeSet;
use std::fs;

use super::Workspace;

const FORBIDDEN_DIFF_DEPS: &[&str] = &[
    "bevy", "bevy_app", "bevy_ecs", "dioxus", "git2", "gix", "vmux_ecs", "vmux_git", "vmux_ui",
];

#[test]
fn vmux_diff_remains_a_pure_leaf_sdk_crate() {
    let root = Workspace::current().0;
    let rel = "crates/sdk/vmux_diff/Cargo.toml";
    let manifest = fs::read_to_string(root.join(rel)).expect("read vmux_diff Cargo.toml");
    let violations = audit_diff_leaf_boundary(rel, &manifest);
    assert!(
        violations.is_empty(),
        "vmux_diff leaf boundary violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_diff_boundary_audit_rejects_ui_bevy_git_and_product_deps() {
    let bad = r#"
[package]
name = "vmux_diff"

[dependencies]
bevy_ecs = "0.20"
dioxus = "0.7"
vmux_git = { path = "../vmux_git" }
vmux_ui = { path = "../vmux_ui" }
vmux_editor = { path = "../../product/feature/vmux_editor" }
"#;
    assert_eq!(
        audit_diff_leaf_boundary("crates/sdk/vmux_diff/Cargo.toml", bad),
        vec![
            "crates/sdk/vmux_diff/Cargo.toml: `vmux_diff` must remain a pure leaf crate without `bevy_ecs`"
                .to_string(),
            "crates/sdk/vmux_diff/Cargo.toml: `vmux_diff` must remain a pure leaf crate without `dioxus`"
                .to_string(),
            "crates/sdk/vmux_diff/Cargo.toml: `vmux_diff` must remain a pure leaf crate without `vmux_git`"
                .to_string(),
            "crates/sdk/vmux_diff/Cargo.toml: `vmux_diff` must remain a pure leaf crate without `vmux_ui`"
                .to_string(),
            "crates/sdk/vmux_diff/Cargo.toml: `vmux_diff` must not depend on product crate `vmux_editor`"
                .to_string(),
        ]
    );
}

fn audit_diff_leaf_boundary(rel: &str, manifest_source: &str) -> Vec<String> {
    let Ok(table) = toml::from_str::<toml::Table>(manifest_source) else {
        return Vec::new();
    };
    let mut deps = BTreeSet::new();
    let mut product_deps = BTreeSet::new();
    let mut collect_table = |section: &toml::Table| {
        for (key, value) in section {
            deps.insert(key.clone());
            if value
                .as_table()
                .and_then(|spec| spec.get("path"))
                .and_then(toml::Value::as_str)
                .is_some_and(|path| path.contains("product/"))
            {
                product_deps.insert(key.clone());
            }
        }
    };
    if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
        collect_table(section);
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target_table in targets.values().filter_map(toml::Value::as_table) {
            if let Some(section) = target_table
                .get("dependencies")
                .and_then(toml::Value::as_table)
            {
                collect_table(section);
            }
        }
    }
    let mut violations = Vec::new();
    for forbidden in FORBIDDEN_DIFF_DEPS {
        if deps.contains(*forbidden) {
            violations.push(format!(
                "{rel}: `vmux_diff` must remain a pure leaf crate without `{forbidden}`"
            ));
        }
    }
    for product in product_deps {
        violations.push(format!(
            "{rel}: `vmux_diff` must not depend on product crate `{product}`"
        ));
    }
    violations
}
