use std::collections::BTreeSet;
use std::path::Path;

use super::Workspace;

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
    ("vmux_mobile", "objc2-quartz-core"),
    ("vmux_browser", "objc2-quartz-core"),
    ("vmux_tui_app", "objc2-quartz-core"),
    ("vmux_window", "objc2-quartz-core"),
];

#[test]
fn workspace_crates_do_not_declare_unused_direct_dependencies() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut manifests = Vec::new();
    collect_manifests(&crates_dir, &mut manifests);
    manifests.sort();

    let mut violations = Vec::new();
    for manifest_path in manifests {
        let rel = manifest_path
            .strip_prefix(&root)
            .unwrap_or(&manifest_path)
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("crates/sdk/vmux_dx/lints/") {
            continue;
        }
        let Ok(manifest_source) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Some(crate_dir) = manifest_path.parent() else {
            continue;
        };
        let mut identifiers = BTreeSet::new();
        collect_rust_identifiers(crate_dir, &mut identifiers);
        for unused in audit_manifest_unused_deps(&manifest_source, &identifiers) {
            violations.push(format!("{rel}: unused direct dependency `{unused}`"));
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
    let mut identifiers = BTreeSet::new();
    identifiers.insert("used_crate".to_string());
    identifiers.insert("vmux_ecs".to_string());
    assert_eq!(
        audit_manifest_unused_deps(manifest, &identifiers),
        vec![
            "dead-crate".to_string(),
            "dead-unix".to_string(),
            "vmux_dead".to_string(),
        ]
    );
}

fn audit_manifest_unused_deps(
    manifest_source: &str,
    identifiers: &BTreeSet<String>,
) -> Vec<String> {
    let Ok(table) = toml::from_str::<toml::Table>(manifest_source) else {
        return Vec::new();
    };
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
        if !identifiers.contains(&ident) {
            unused.push(dep);
        }
    }
    unused
}

fn collect_manifests(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            collect_manifests(&path, out);
        } else if path.file_name().and_then(|name| name.to_str()) == Some("Cargo.toml") {
            out.push(path);
        }
    }
}

fn collect_rust_identifiers(dir: &Path, identifiers: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            collect_rust_identifiers(&path, identifiers);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs")
            && let Ok(source) = std::fs::read_to_string(&path)
        {
            for token in source.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
                if !token.is_empty() {
                    identifiers.insert(token.to_string());
                }
            }
        }
    }
}
