use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::Workspace;

const FORBIDDEN_TUI_DEPS: &[&str] = &["bevy_cef", "vmux_cef", "vmux_browser", "vmux_desktop"];

const FORBIDDEN_TUI_SOURCE_TOKENS: &[&str] = &["bevy_cef", "vmux_cef", "LayoutCef"];

const ALLOWED_TUI_PRODUCT_DEPS: &[&str] = &[
    "vmux_acp",
    "vmux_app",
    "vmux_command",
    "vmux_input",
    "vmux_layout",
    "vmux_process",
    "vmux_setting",
    "vmux_shortcut",
    "vmux_space",
    "vmux_terminal",
];

const ALLOWED_TUI_VMUX_APP_FEATURES: &[&str] = &[
    "command",
    "ecs",
    "flex",
    "jobs",
    "layout",
    "layout-runtime",
    "runtime",
    "setting",
    "shortcut",
    "space",
];

#[test]
fn vmux_tui_forbids_cef_and_desktop_deps_and_freezes_product_deps() {
    let root = Workspace::current().0;
    let manifest_path = root.join("crates/product/vmux_tui/Cargo.toml");
    let content = fs::read_to_string(&manifest_path).expect("read vmux_tui/Cargo.toml");
    let product_crates = collect_product_crate_names(&root.join("crates/product"));
    let allowed_deps: BTreeSet<String> = ALLOWED_TUI_PRODUCT_DEPS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let allowed_features: BTreeSet<String> = ALLOWED_TUI_VMUX_APP_FEATURES
        .iter()
        .map(|name| (*name).to_string())
        .collect();

    assert_eq!(
        allowed_deps.len(),
        ALLOWED_TUI_PRODUCT_DEPS.len(),
        "ALLOWED_TUI_PRODUCT_DEPS must not contain duplicates"
    );
    assert_eq!(
        allowed_features.len(),
        ALLOWED_TUI_VMUX_APP_FEATURES.len(),
        "ALLOWED_TUI_VMUX_APP_FEATURES must not contain duplicates"
    );

    let report = evaluate_tui_manifest(&content, &product_crates, &allowed_deps, &allowed_features);
    assert!(report.is_ok(), "{}", report.unwrap_err());
}

#[test]
fn vmux_tui_sources_do_not_reference_cef_or_layout_cef() {
    let root = Workspace::current().0;
    let src_dir = root.join("crates/product/vmux_tui/src");
    let violations = collect_forbidden_source_tokens(&root, &src_dir);
    assert!(
        violations.is_empty(),
        "crates/product/vmux_tui/src must not reference CEF or desktop LayoutCef internals:\n{}",
        violations.join("\n")
    );
}

#[test]
fn tui_boundary_guard_rejects_cef_new_product_deps_stale_entries_and_new_app_features() {
    let product_crates: BTreeSet<String> = [
        "vmux_app",
        "vmux_browser",
        "vmux_editor",
        "vmux_layout",
        "vmux_space",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let allowed_deps: BTreeSet<String> = ["vmux_app", "vmux_layout"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let allowed_features: BTreeSet<String> =
        ["ecs", "layout"].into_iter().map(str::to_string).collect();

    let clean = r#"
[package]
name = "vmux_tui_app"

[dependencies]
vmux_app = { path = "../vmux_app", features = ["ecs", "layout"] }
vmux_layout = { path = "../feature/vmux_layout" }
vmux_ecs = { path = "../../sdk/vmux_ecs" }
"#;
    assert!(
        evaluate_tui_manifest(clean, &product_crates, &allowed_deps, &allowed_features).is_ok()
    );

    let regressed = r#"
[package]
name = "vmux_tui_app"

[dependencies]
bevy_cef = { workspace = true }
vmux_app = { path = "../vmux_app", features = ["ecs", "layout", "history"] }
vmux_layout = { path = "../feature/vmux_layout" }
vmux_editor = { path = "../feature/vmux_editor" }
"#;
    let err = evaluate_tui_manifest(regressed, &product_crates, &allowed_deps, &allowed_features)
        .unwrap_err();
    assert!(err.contains("bevy_cef"), "{err}");
    assert!(err.contains("vmux_editor"), "{err}");
    assert!(err.contains("history"), "{err}");

    let shrunk = r#"
[package]
name = "vmux_tui_app"

[dependencies]
vmux_app = { path = "../vmux_app", features = ["ecs"] }
"#;
    let stale = evaluate_tui_manifest(shrunk, &product_crates, &allowed_deps, &allowed_features)
        .unwrap_err();
    assert!(stale.contains("vmux_layout"), "{stale}");
    assert!(stale.contains("layout"), "{stale}");
}

#[test]
fn tui_source_guard_catches_cef_tokens_in_source_code() {
    let bad = "use bevy_cef::prelude::Browsers;\nuse vmux_layout::LayoutCef;\n";
    let found = find_forbidden_tokens(bad);
    assert_eq!(
        found,
        BTreeSet::from(["LayoutCef".to_string(), "bevy_cef".to_string()])
    );

    let clean = "use vmux_layout::state::LayoutUiState;\n";
    assert!(find_forbidden_tokens(clean).is_empty());
}

fn evaluate_tui_manifest(
    content: &str,
    product_crates: &BTreeSet<String>,
    allowed_product_deps: &BTreeSet<String>,
    allowed_app_features: &BTreeSet<String>,
) -> Result<(), String> {
    let value: toml::Value =
        toml::from_str(content).map_err(|error| format!("parse Cargo.toml: {error}"))?;
    let all_deps = collect_manifest_deps(&value);
    let mut errors = Vec::new();

    let forbidden: Vec<&str> = FORBIDDEN_TUI_DEPS
        .iter()
        .copied()
        .filter(|dep| all_deps.contains(*dep))
        .collect();
    if !forbidden.is_empty() {
        errors.push(format!(
            "vmux_tui must never depend on CEF/browser/desktop crates: {:?}",
            forbidden
        ));
    }

    let actual_product_deps: BTreeSet<String> = all_deps
        .iter()
        .filter(|dep| product_crates.contains(*dep))
        .cloned()
        .collect();
    let unexpected_deps: Vec<&String> = actual_product_deps
        .difference(allowed_product_deps)
        .collect();
    let stale_deps: Vec<&String> = allowed_product_deps
        .difference(&actual_product_deps)
        .collect();
    if !unexpected_deps.is_empty() {
        errors.push(format!(
            "unexpected product/feature dependencies in vmux_tui/Cargo.toml (do not grow vmux_tui coupling): {:?}",
            unexpected_deps
        ));
    }
    if !stale_deps.is_empty() {
        errors.push(format!(
            "stale entries in ALLOWED_TUI_PRODUCT_DEPS (ratchet down tui_boundaries.rs by removing): {:?}",
            stale_deps
        ));
    }

    let actual_app_features = collect_vmux_app_features(&value);
    let unexpected_features: Vec<&String> = actual_app_features
        .difference(allowed_app_features)
        .collect();
    let stale_features: Vec<&String> = allowed_app_features
        .difference(&actual_app_features)
        .collect();
    if !unexpected_features.is_empty() {
        errors.push(format!(
            "unexpected vmux_app features enabled by vmux_tui/Cargo.toml: {:?}",
            unexpected_features
        ));
    }
    if !stale_features.is_empty() {
        errors.push(format!(
            "stale entries in ALLOWED_TUI_VMUX_APP_FEATURES (ratchet down tui_boundaries.rs by removing): {:?}",
            stale_features
        ));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn collect_manifest_deps(value: &toml::Value) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = value.get(section).and_then(toml::Value::as_table) {
            collect_dep_names(table, &mut deps);
        }
    }
    if let Some(targets) = value.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(table) = target.get(section).and_then(toml::Value::as_table) {
                    collect_dep_names(table, &mut deps);
                }
            }
        }
    }
    deps
}

fn collect_dep_names(table: &toml::map::Map<String, toml::Value>, out: &mut BTreeSet<String>) {
    for (key, spec) in table {
        let name = spec
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(key.as_str());
        out.insert(name.to_string());
    }
}

fn collect_vmux_app_features(value: &toml::Value) -> BTreeSet<String> {
    let mut features = BTreeSet::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = value.get(section).and_then(toml::Value::as_table) {
            collect_vmux_app_features_from_table(table, &mut features);
        }
    }
    if let Some(targets) = value.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(table) = target.get(section).and_then(toml::Value::as_table) {
                    collect_vmux_app_features_from_table(table, &mut features);
                }
            }
        }
    }
    features
}

fn collect_vmux_app_features_from_table(
    table: &toml::map::Map<String, toml::Value>,
    out: &mut BTreeSet<String>,
) {
    for (key, spec) in table {
        let name = spec
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(key.as_str());
        if name != "vmux_app" {
            continue;
        }
        if let Some(items) = spec.get("features").and_then(toml::Value::as_array) {
            for item in items.iter().filter_map(toml::Value::as_str) {
                out.insert(item.to_string());
            }
        }
    }
}

fn collect_product_crate_names(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    visit_product_manifests(dir, &mut names);
    names.remove("vmux_tui_app");
    names
}

fn visit_product_manifests(dir: &Path, names: &mut BTreeSet<String>) {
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
            visit_product_manifests(&path, names);
            continue;
        }
        if name != "Cargo.toml" {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(value) = toml::from_str::<toml::Value>(&content)
            && let Some(pkg) = value
                .get("package")
                .and_then(|pkg| pkg.get("name"))
                .and_then(toml::Value::as_str)
        {
            names.insert(pkg.to_string());
        }
    }
}

fn collect_forbidden_source_tokens(root: &Path, dir: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    visit_tui_sources(root, dir, &mut violations);
    violations
}

fn visit_tui_sources(root: &Path, dir: &Path, violations: &mut Vec<String>) {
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
            visit_tui_sources(root, &path, violations);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let found = find_forbidden_tokens(&source);
        if !found.is_empty() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            violations.push(format!("{rel}: {:?}", found));
        }
    }
}

fn find_forbidden_tokens(source: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for token in source.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
        if FORBIDDEN_TUI_SOURCE_TOKENS.contains(&token) {
            found.insert(token.to_string());
        }
    }
    found
}
