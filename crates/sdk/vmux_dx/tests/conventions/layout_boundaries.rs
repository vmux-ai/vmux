use std::collections::BTreeSet;
use std::path::Path;

use super::Workspace;

const ALLOWED_LAYOUT_DEPENDENTS: &[&str] =
    &["vmux_app", "vmux_browser", "vmux_desktop", "vmux_tui_app"];

const ALLOWED_LAYOUT_SIBLING_FEATURE_DEPS: &[&str] = &[];

#[test]
fn only_allowlisted_workspace_crates_may_depend_on_vmux_layout() {
    let root = Workspace::current().0;
    let actual = collect_layout_dependents(&root.join("crates"));
    let allowed: BTreeSet<String> = ALLOWED_LAYOUT_DEPENDENTS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let report = evaluate_layout_dependents(&actual, &allowed);
    assert!(report.is_ok(), "{}", report.unwrap_err());
    let sibling_features = collect_sibling_feature_crates(&root.join("crates/product/feature"));
    let sibling_dependents: Vec<&String> = actual.intersection(&sibling_features).collect();
    assert!(
        sibling_dependents.is_empty(),
        "sibling feature crates under crates/product/feature/* are permanently forbidden from depending on vmux_layout (VMX-1001 Wave C1): {:?}",
        sibling_dependents
    );
}

#[test]
fn vmux_layout_only_depends_on_allowlisted_sibling_feature_crates() {
    let root = Workspace::current().0;
    let sibling_features = collect_sibling_feature_crates(&root.join("crates/product/feature"));
    let manifest =
        std::fs::read_to_string(root.join("crates/product/feature/vmux_layout/Cargo.toml"))
            .expect("read vmux_layout/Cargo.toml");
    let actual = manifest_sibling_feature_deps(&manifest, &sibling_features);
    let allowed: BTreeSet<String> = ALLOWED_LAYOUT_SIBLING_FEATURE_DEPS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let report = evaluate_layout_sibling_deps(&actual, &allowed);
    assert!(report.is_ok(), "{}", report.unwrap_err());
}

#[test]
fn vmux_layout_does_not_own_checkout_implementation_or_worktree_storage() {
    let root = Workspace::current().0;
    let layout_root = root.join("crates/product/feature/vmux_layout");
    for forbidden in [
        "src/host/checkout.rs",
        "src/host/checkout",
        "src/storage.rs",
        "src/fingerprint.rs",
    ] {
        assert!(
            !layout_root.join(forbidden).exists(),
            "vmux_layout must not reintroduce `{forbidden}`; worktree checkout lifecycle and storage live in crates/sdk/vmux_worktree (VMX-1002)"
        );
    }
    let manifest = std::fs::read_to_string(layout_root.join("Cargo.toml"))
        .expect("read vmux_layout/Cargo.toml");
    let forbidden_deps: BTreeSet<String> = ["sha2", "vmux_job"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let found = manifest_sibling_feature_deps(&manifest, &forbidden_deps);
    assert!(
        found.is_empty(),
        "vmux_layout/Cargo.toml must not reintroduce checkout-only dependencies {:?} (VMX-1002)",
        found
    );
}

#[test]
fn layout_sibling_dep_guard_rejects_new_sibling_deps_and_stale_allowlist_entries() {
    let allowed: BTreeSet<String> = ["vmux_command", "vmux_input", "vmux_tool"]
        .into_iter()
        .map(str::to_string)
        .collect();

    let clean = allowed.clone();
    assert!(evaluate_layout_sibling_deps(&clean, &allowed).is_ok());

    let regressed: BTreeSet<String> =
        ["vmux_annotation", "vmux_command", "vmux_input", "vmux_tool"]
            .into_iter()
            .map(str::to_string)
            .collect();
    let err = evaluate_layout_sibling_deps(&regressed, &allowed).unwrap_err();
    assert!(err.contains("vmux_annotation"), "{err}");

    let shrunk: BTreeSet<String> = ["vmux_command", "vmux_input"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let stale = evaluate_layout_sibling_deps(&shrunk, &allowed).unwrap_err();
    assert!(stale.contains("vmux_tool"), "{stale}");
}

#[test]
fn layout_boundary_guard_rejects_new_dependents_and_stale_allowlist_entries() {
    let allowed: BTreeSet<String> = ["vmux_app", "vmux_desktop"]
        .into_iter()
        .map(str::to_string)
        .collect();

    let clean: BTreeSet<String> = ["vmux_app", "vmux_desktop"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert!(evaluate_layout_dependents(&clean, &allowed).is_ok());

    let regressed: BTreeSet<String> = ["vmux_app", "vmux_desktop", "vmux_gallery"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let err = evaluate_layout_dependents(&regressed, &allowed).unwrap_err();
    assert!(err.contains("vmux_gallery"), "{err}");

    let shrunk: BTreeSet<String> = ["vmux_app"].into_iter().map(str::to_string).collect();
    let stale = evaluate_layout_dependents(&shrunk, &allowed).unwrap_err();
    assert!(stale.contains("vmux_desktop"), "{stale}");
}

#[test]
fn manifest_parser_detects_direct_and_target_gated_vmux_layout_dependencies() {
    let direct = r#"
[package]
name = "vmux_gallery"
[dependencies]
vmux_layout = { path = "../vmux_layout" }
"#;
    assert_eq!(
        manifest_layout_dependent(direct).as_deref(),
        Some("vmux_gallery")
    );

    let target_gated = r#"
[package]
name = "vmux_tasks"
[target.'cfg(not(target_os = "ios"))'.dependencies]
vmux_layout = { path = "../vmux_layout", optional = true }
"#;
    assert_eq!(
        manifest_layout_dependent(target_gated).as_deref(),
        Some("vmux_tasks")
    );

    let dev_dep = r#"
[package]
name = "vmux_setting"
[dev-dependencies]
vmux_layout = { path = "../vmux_layout" }
"#;
    assert_eq!(
        manifest_layout_dependent(dev_dep).as_deref(),
        Some("vmux_setting")
    );

    let renamed = r#"
[package]
name = "vmux_workflow"
[dependencies]
layout = { package = "vmux_layout", path = "../vmux_layout" }
"#;
    assert_eq!(
        manifest_layout_dependent(renamed).as_deref(),
        Some("vmux_workflow")
    );

    let independent = r#"
[package]
name = "vmux_bookmark"
[dependencies]
vmux_ecs = { path = "../../../sdk/vmux_ecs" }
"#;
    assert_eq!(manifest_layout_dependent(independent), None);
}

fn evaluate_layout_dependents(
    actual: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
) -> Result<(), String> {
    let unexpected: Vec<&String> = actual.difference(allowed).collect();
    let stale: Vec<&String> = allowed.difference(actual).collect();
    if unexpected.is_empty() && stale.is_empty() {
        return Ok(());
    }
    let mut lines = Vec::new();
    if !unexpected.is_empty() {
        lines.push(format!(
            "unexpected crates depending on vmux_layout (move shared contracts to vmux_ecs/vmux_setting/vmux_api instead): {:?}",
            unexpected
        ));
    }
    if !stale.is_empty() {
        lines.push(format!(
            "stale entries in ALLOWED_LAYOUT_DEPENDENTS (ratchet down the allowlist by removing): {:?}",
            stale
        ));
    }
    Err(lines.join("\n"))
}

fn collect_layout_dependents(dir: &Path) -> BTreeSet<String> {
    let mut dependents = BTreeSet::new();
    visit_manifests(dir, &mut dependents);
    dependents
}

fn visit_manifests(dir: &Path, dependents: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "node_modules") {
                continue;
            }
            visit_manifests(&path, dependents);
            continue;
        }
        if name != "Cargo.toml" {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(pkg) = manifest_layout_dependent(&content) {
            dependents.insert(pkg);
        }
    }
}

fn manifest_layout_dependent(content: &str) -> Option<String> {
    let value: toml::Value = toml::from_str(content).ok()?;
    let name = value.get("package")?.get("name")?.as_str()?.to_string();
    if name == "vmux_layout" {
        return None;
    }
    if table_depends_on_layout(&value) {
        Some(name)
    } else {
        None
    }
}

fn table_depends_on_layout(value: &toml::Value) -> bool {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = value.get(section).and_then(toml::Value::as_table)
            && deps_table_has_layout(table)
        {
            return true;
        }
    }
    if let Some(targets) = value.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(table) = target.get(section).and_then(toml::Value::as_table)
                    && deps_table_has_layout(table)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn evaluate_layout_sibling_deps(
    actual: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
) -> Result<(), String> {
    let unexpected: Vec<&String> = actual.difference(allowed).collect();
    let stale: Vec<&String> = allowed.difference(actual).collect();
    if unexpected.is_empty() && stale.is_empty() {
        return Ok(());
    }
    let mut lines = Vec::new();
    if !unexpected.is_empty() {
        lines.push(format!(
            "unexpected sibling crates/product/feature/* dependencies in vmux_layout/Cargo.toml (VMX-968): {:?}",
            unexpected
        ));
    }
    if !stale.is_empty() {
        lines.push(format!(
            "stale entries in ALLOWED_LAYOUT_SIBLING_FEATURE_DEPS (ratchet down the allowlist by removing): {:?}",
            stale
        ));
    }
    Err(lines.join("\n"))
}

fn collect_sibling_feature_crates(feature_dir: &Path) -> BTreeSet<String> {
    let mut crates = BTreeSet::new();
    let Ok(entries) = std::fs::read_dir(feature_dir) else {
        return crates;
    };
    for entry in entries.flatten() {
        let path = entry.path().join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(value) = toml::from_str::<toml::Value>(&content)
            && let Some(name) = value
                .get("package")
                .and_then(|pkg| pkg.get("name"))
                .and_then(toml::Value::as_str)
            && name != "vmux_layout"
        {
            crates.insert(name.to_string());
        }
    }
    crates
}

fn manifest_sibling_feature_deps(
    content: &str,
    sibling_features: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Ok(value) = toml::from_str::<toml::Value>(content) else {
        return found;
    };
    collect_matching_deps_from_table(&value, sibling_features, &mut found);
    if let Some(targets) = value.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            collect_matching_deps_from_table(target, sibling_features, &mut found);
        }
    }
    found
}

fn collect_matching_deps_from_table(
    value: &toml::Value,
    sibling_features: &BTreeSet<String>,
    found: &mut BTreeSet<String>,
) {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(table) = value.get(section).and_then(toml::Value::as_table) else {
            continue;
        };
        for (key, spec) in table {
            let pkg = spec
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key.as_str());
            if sibling_features.contains(pkg) {
                found.insert(pkg.to_string());
            }
        }
    }
}

fn deps_table_has_layout(table: &toml::map::Map<String, toml::Value>) -> bool {
    for (key, spec) in table {
        if key == "vmux_layout" {
            return true;
        }
        if spec
            .get("package")
            .and_then(toml::Value::as_str)
            .is_some_and(|pkg| pkg == "vmux_layout")
        {
            return true;
        }
    }
    false
}
