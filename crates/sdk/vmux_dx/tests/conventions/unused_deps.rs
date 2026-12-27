use std::collections::{BTreeSet, HashSet};

use super::support::workspace_index;

const MACRO_IMPLIED_DEPS: &[&str] = &[
    "serde",
    "rkyv",
    "bevy_reflect",
    "inventory",
    "bevy_ecs",
    "bevy_asset",
];

const FEATURE_UNIFICATION_ALLOWLIST: &[(&str, &str)] = &[
    ("vmux_inspect", "bevy_utils"),
    ("vmux_test", "bevy_utils"),
    ("vmux_mobile", "objc2-quartz-core"),
    ("vmux_browser", "objc2-quartz-core"),
    ("vmux_tui", "objc2-quartz-core"),
    ("vmux_window", "objc2-quartz-core"),
];

#[test]
fn workspace_crates_do_not_declare_unused_direct_dependencies() {
    let rust_files = workspace_index().rust_files();
    let mut violations = Vec::new();
    for manifest in workspace_index().manifests() {
        if manifest.is_lints {
            continue;
        }
        let prefix = format!("{}/", manifest.crate_root);
        let mut identifiers: HashSet<&str> = HashSet::new();
        for file in rust_files {
            if !file.rel_path.starts_with(&prefix) {
                continue;
            }
            for token in file
                .source
                .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            {
                if !token.is_empty() {
                    identifiers.insert(token);
                }
            }
        }
        for unused in audit_manifest_unused_deps_table(&manifest.table, &identifiers) {
            violations.push(format!(
                "{}: unused direct dependency `{unused}`",
                manifest.rel_path
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "remove unreferenced direct dependencies (or document explicit feature unification in unused_deps.rs):\n{}",
        violations.join("\n")
    );
}

#[test]
fn unused_dependency_audit_rejects_unreferenced_crates_and_allows_used_and_macro_crates() {
    let manifest = r#"
[package]
name = "demo_crate"

[dependencies]
serde = { version = "1", features = ["derive"] }
used-crate = "1"
dead-crate = "2"
vmux_ecs = { path = "../vmux_ecs" }
vmux_dead = { path = "../vmux_dead" }

[target.'cfg(unix)'.dependencies]
dead-unix = "0.2"
"#;
    let identifiers = HashSet::from(["used_crate", "vmux_ecs"]);
    let table = toml::from_str::<toml::Table>(manifest).expect("parse fixture manifest");
    assert_eq!(
        audit_manifest_unused_deps_table(&table, &identifiers),
        vec![
            "dead-crate".to_string(),
            "dead-unix".to_string(),
            "vmux_dead".to_string(),
        ]
    );
}

fn audit_manifest_unused_deps_table(
    table: &toml::Table,
    identifiers: &HashSet<&str>,
) -> Vec<String> {
    let crate_name = table
        .get("package")
        .and_then(toml::Value::as_table)
        .and_then(|pkg| pkg.get("name"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    let mut deps = BTreeSet::new();
    if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
        for key in section.keys() {
            deps.insert(key.clone());
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target_table in targets.values().filter_map(toml::Value::as_table) {
            if let Some(section) = target_table
                .get("dependencies")
                .and_then(toml::Value::as_table)
            {
                for key in section.keys() {
                    deps.insert(key.clone());
                }
            }
        }
    }
    let mut unused = Vec::new();
    for dep in deps {
        if MACRO_IMPLIED_DEPS.contains(&dep.as_str())
            || FEATURE_UNIFICATION_ALLOWLIST.contains(&(crate_name, dep.as_str()))
        {
            continue;
        }
        let ident = dep.replace('-', "_");
        if !identifiers.contains(ident.as_str()) {
            unused.push(dep);
        }
    }
    unused
}
