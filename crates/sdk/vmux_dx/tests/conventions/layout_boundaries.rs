use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use toml::map::Map;

use super::Workspace;

const ALLOWED_SHELL_DEPENDENTS: &[&str] = &["vmux_app", "vmux_desktop", "vmux_tui"];

const ALLOWED_SHELL_SIBLING_FEATURE_DEPS: &[&str] = &[];

#[test]
fn only_allowlisted_workspace_crates_may_depend_on_vmux_shell() {
    let root = Workspace::current().0;
    let actual = collect_shell_dependents(&root.join("crates"));
    let allowed: BTreeSet<String> = ALLOWED_SHELL_DEPENDENTS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let report = evaluate_shell_dependents(&actual, &allowed);
    assert!(report.is_ok(), "{}", report.unwrap_err());
    let sibling_features = collect_sibling_feature_crates(&root.join("crates/product"));
    let sibling_dependents: Vec<&String> = actual.intersection(&sibling_features).collect();
    assert!(
        sibling_dependents.is_empty(),
        "sibling product plugin crates under crates/product/* are permanently forbidden from depending on vmux_shell (VMX-1001 Wave C1 / VMX-1084): {:?}",
        sibling_dependents
    );
}

#[test]
fn vmux_shell_only_depends_on_allowlisted_sibling_feature_crates() {
    let root = Workspace::current().0;
    let sibling_features = collect_sibling_feature_crates(&root.join("crates/product"));
    let manifest = fs::read_to_string(root.join("crates/product/vmux_shell/Cargo.toml"))
        .expect("read vmux_shell/Cargo.toml");
    let actual = manifest_sibling_feature_deps(&manifest, &sibling_features);
    let allowed: BTreeSet<String> = ALLOWED_SHELL_SIBLING_FEATURE_DEPS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let report = evaluate_shell_sibling_deps(&actual, &allowed);
    assert!(report.is_ok(), "{}", report.unwrap_err());
}

#[test]
fn vmux_shell_does_not_own_checkout_implementation_or_worktree_storage() {
    let root = Workspace::current().0;
    let shell_root = root.join("crates/product/vmux_shell");
    for forbidden in [
        "src/host/checkout.rs",
        "src/host/checkout",
        "src/storage.rs",
        "src/fingerprint.rs",
    ] {
        assert!(
            !shell_root.join(forbidden).exists(),
            "vmux_shell must not reintroduce `{forbidden}`; worktree checkout lifecycle and storage live in crates/sdk/vmux_git (VMX-1002)"
        );
    }
    let manifest =
        fs::read_to_string(shell_root.join("Cargo.toml")).expect("read vmux_shell/Cargo.toml");
    let forbidden_deps: BTreeSet<String> = ["sha2", "vmux_job"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let found = manifest_sibling_feature_deps(&manifest, &forbidden_deps);
    assert!(
        found.is_empty(),
        "vmux_shell/Cargo.toml must not reintroduce checkout-only dependencies {:?} (VMX-1002)",
        found
    );
}

#[test]
fn shell_sibling_dep_guard_rejects_new_sibling_deps_and_stale_allowlist_entries() {
    let allowed: BTreeSet<String> = ["vmux_command", "vmux_input", "vmux_tool"]
        .into_iter()
        .map(str::to_string)
        .collect();

    let clean = allowed.clone();
    assert!(evaluate_shell_sibling_deps(&clean, &allowed).is_ok());

    let regressed: BTreeSet<String> =
        ["vmux_annotation", "vmux_command", "vmux_input", "vmux_tool"]
            .into_iter()
            .map(str::to_string)
            .collect();
    let err = evaluate_shell_sibling_deps(&regressed, &allowed).unwrap_err();
    assert!(err.contains("vmux_annotation"), "{err}");

    let shrunk: BTreeSet<String> = ["vmux_command", "vmux_input"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let stale = evaluate_shell_sibling_deps(&shrunk, &allowed).unwrap_err();
    assert!(stale.contains("vmux_tool"), "{stale}");
}

#[test]
fn shell_boundary_guard_rejects_new_dependents_and_stale_allowlist_entries() {
    let allowed: BTreeSet<String> = ["vmux_app", "vmux_desktop"]
        .into_iter()
        .map(str::to_string)
        .collect();

    let clean: BTreeSet<String> = ["vmux_app", "vmux_desktop"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert!(evaluate_shell_dependents(&clean, &allowed).is_ok());

    let regressed: BTreeSet<String> = ["vmux_app", "vmux_desktop", "vmux_gallery"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let err = evaluate_shell_dependents(&regressed, &allowed).unwrap_err();
    assert!(err.contains("vmux_gallery"), "{err}");

    let shrunk: BTreeSet<String> = ["vmux_app"].into_iter().map(str::to_string).collect();
    let stale = evaluate_shell_dependents(&shrunk, &allowed).unwrap_err();
    assert!(stale.contains("vmux_desktop"), "{stale}");
}

#[test]
fn manifest_parser_detects_direct_and_target_gated_vmux_shell_dependencies() {
    let direct = r#"
[package]
name = "vmux_gallery"
[dependencies]
vmux_shell = { path = "../vmux_shell" }
"#;
    assert_eq!(
        manifest_shell_dependent(direct).as_deref(),
        Some("vmux_gallery")
    );

    let target_gated = r#"
[package]
name = "vmux_board"
[target.'cfg(not(target_os = "ios"))'.dependencies]
vmux_shell = { path = "../vmux_shell", optional = true }
"#;
    assert_eq!(
        manifest_shell_dependent(target_gated).as_deref(),
        Some("vmux_board")
    );

    let dev_dep = r#"
[package]
name = "vmux_setting"
[dev-dependencies]
vmux_shell = { path = "../vmux_shell" }
"#;
    assert_eq!(
        manifest_shell_dependent(dev_dep).as_deref(),
        Some("vmux_setting")
    );

    let renamed = r#"
[package]
name = "vmux_workflow"
[dependencies]
shell = { package = "vmux_shell", path = "../vmux_shell" }
"#;
    assert_eq!(
        manifest_shell_dependent(renamed).as_deref(),
        Some("vmux_workflow")
    );

    let sdk_layout_allowed = r#"
[package]
name = "vmux_command"
[dependencies]
vmux_layout = { path = "../../sdk/vmux_layout" }
"#;
    assert_eq!(manifest_shell_dependent(sdk_layout_allowed), None);
}

fn evaluate_shell_dependents(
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
            "unexpected crates depending on vmux_shell (depend on crates/sdk/vmux_layout or vmux_ecs/vmux_api instead): {:?}",
            unexpected
        ));
    }
    if !stale.is_empty() {
        lines.push(format!(
            "stale entries in ALLOWED_SHELL_DEPENDENTS (ratchet down the allowlist by removing): {:?}",
            stale
        ));
    }
    Err(lines.join("\n"))
}

fn collect_shell_dependents(dir: &Path) -> BTreeSet<String> {
    let mut dependents = BTreeSet::new();
    visit_manifests(dir, &mut dependents);
    dependents
}

fn visit_manifests(dir: &Path, dependents: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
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
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(pkg) = manifest_shell_dependent(&content) {
            dependents.insert(pkg);
        }
    }
}

fn manifest_shell_dependent(content: &str) -> Option<String> {
    let value: toml::Value = toml::from_str(content).ok()?;
    let name = value.get("package")?.get("name")?.as_str()?.to_string();
    if name == "vmux_shell" {
        return None;
    }
    if table_depends_on_shell(&value) {
        Some(name)
    } else {
        None
    }
}

fn table_depends_on_shell(value: &toml::Value) -> bool {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = value.get(section).and_then(toml::Value::as_table)
            && deps_table_has_shell(table)
        {
            return true;
        }
    }
    if let Some(targets) = value.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(table) = target.get(section).and_then(toml::Value::as_table)
                    && deps_table_has_shell(table)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn evaluate_shell_sibling_deps(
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
            "unexpected sibling crates/product/* dependencies in vmux_shell/Cargo.toml (VMX-968): {:?}",
            unexpected
        ));
    }
    if !stale.is_empty() {
        lines.push(format!(
            "stale entries in ALLOWED_SHELL_SIBLING_FEATURE_DEPS (ratchet down the allowlist by removing): {:?}",
            stale
        ));
    }
    Err(lines.join("\n"))
}

fn collect_sibling_feature_crates(feature_dir: &Path) -> BTreeSet<String> {
    let mut crates = BTreeSet::new();
    let Ok(entries) = fs::read_dir(feature_dir) else {
        return crates;
    };
    for entry in entries.flatten() {
        let path = entry.path().join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(value) = toml::from_str::<toml::Value>(&content)
            && let Some(name) = value
                .get("package")
                .and_then(|pkg| pkg.get("name"))
                .and_then(toml::Value::as_str)
            && !matches!(name, "vmux_shell" | "vmux_app" | "vmux_contract")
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

fn deps_table_has_shell(table: &Map<String, toml::Value>) -> bool {
    for (key, spec) in table {
        if key == "vmux_shell" {
            return true;
        }
        if spec
            .get("package")
            .and_then(toml::Value::as_str)
            .is_some_and(|pkg| pkg == "vmux_shell")
        {
            return true;
        }
    }
    false
}
