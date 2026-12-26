use std::collections::BTreeSet;
use std::path::Path;

use super::Workspace;

const FORBIDDEN_VMUX_LSP_DEPS: &[&str] = &[
    "bevy",
    "bevy_cef",
    "vmux_cef",
    "bevy_winit",
    "dioxus",
    "syntect",
    "vmux_app",
    "vmux_browser",
    "vmux_editor",
    "vmux_page",
    "vmux_ui",
    "vmux_webview",
    "vmux_window",
];

const FORBIDDEN_EDITOR_LSP_MODULES: &[&str] = &[
    "catalog.rs",
    "catalog_archive.rs",
    "catalog_runtime.rs",
    "client.rs",
    "framing.rs",
    "install_runtime",
    "install_runtime.rs",
    "inventory.rs",
    "lint.rs",
    "purl.rs",
    "reader.rs",
    "registry.rs",
    "removal.rs",
    "server_request.rs",
    "store.rs",
    "target.rs",
    "tool_runtime",
    "tool_runtime.rs",
    "uri.rs",
    "wire.rs",
    "workspace_edit.rs",
];

const FORBIDDEN_EDITOR_DIRECT_LSP_DEPS: &[&str] = &[
    "flate2",
    "lsp-types",
    "sha2",
    "vmux_artifact",
    "vmux_process",
    "zip",
];

#[test]
fn vmux_lsp_has_zero_ui_or_product_dependencies() {
    let root = Workspace::current().0;
    let manifest_path = root.join("crates/sdk/vmux_lsp/Cargo.toml");
    let source = std::fs::read_to_string(&manifest_path).expect("read vmux_lsp Cargo.toml");
    let violations = audit_vmux_lsp_manifest(&source);
    assert!(
        violations.is_empty(),
        "crates/sdk/vmux_lsp must remain UI-free and product-free:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_editor_keeps_lsp_runtime_and_protocol_in_vmux_lsp() {
    let root = Workspace::current().0;
    let lsp_dir = root.join("crates/product/feature/vmux_editor/src/host/lsp");
    let mut entries = BTreeSet::new();
    for entry in std::fs::read_dir(&lsp_dir).expect("read vmux_editor host/lsp") {
        let entry = entry.expect("dir entry");
        if let Some(name) = entry.file_name().to_str() {
            entries.insert(name.to_string());
        }
    }
    let module_violations = audit_editor_lsp_entries(&entries);
    assert!(
        module_violations.is_empty(),
        "LSP protocol/client/runtime modules belong in `crates/sdk/vmux_lsp`, not `vmux_editor/src/host/lsp/`:\n{}",
        module_violations.join("\n")
    );

    let editor_manifest =
        std::fs::read_to_string(root.join("crates/product/feature/vmux_editor/Cargo.toml"))
            .expect("read vmux_editor Cargo.toml");
    let dep_violations = audit_editor_manifest_lsp_deps(&editor_manifest);
    assert!(
        dep_violations.is_empty(),
        "vmux_editor must consume LSP runtime/protocol dependencies through `vmux_lsp`:\n{}",
        dep_violations.join("\n")
    );
}

#[test]
fn lsp_boundary_auditors_reject_regressions() {
    let bad_lsp_manifest = r#"
[package]
name = "vmux_lsp"

[dependencies]
vmux_ui = { path = "../vmux_ui" }
vmux_editor = { path = "../../product/feature/vmux_editor" }
dioxus = "0.7"
"#;
    assert_eq!(
        audit_vmux_lsp_manifest(bad_lsp_manifest),
        vec![
            "crates/sdk/vmux_lsp/Cargo.toml: forbidden dependency `dioxus`".to_string(),
            "crates/sdk/vmux_lsp/Cargo.toml: forbidden dependency `vmux_editor`".to_string(),
            "crates/sdk/vmux_lsp/Cargo.toml: forbidden dependency `vmux_ui`".to_string(),
        ]
    );

    let bad_entries = BTreeSet::from([
        "manager.rs".to_string(),
        "client.rs".to_string(),
        "framing.rs".to_string(),
        "install_runtime".to_string(),
    ]);
    assert_eq!(
        audit_editor_lsp_entries(&bad_entries),
        vec![
            "crates/product/feature/vmux_editor/src/host/lsp/client.rs: belongs in `crates/sdk/vmux_lsp`".to_string(),
            "crates/product/feature/vmux_editor/src/host/lsp/framing.rs: belongs in `crates/sdk/vmux_lsp`".to_string(),
            "crates/product/feature/vmux_editor/src/host/lsp/install_runtime: belongs in `crates/sdk/vmux_lsp`".to_string(),
        ]
    );

    let bad_editor_manifest = r#"
[package]
name = "vmux_editor"

[dependencies]
lsp-types = "0.97"
vmux_artifact = { path = "../../../sdk/vmux_artifact" }
"#;
    assert_eq!(
        audit_editor_manifest_lsp_deps(bad_editor_manifest),
        vec![
            "crates/product/feature/vmux_editor/Cargo.toml: direct dependency `lsp-types` belongs in `crates/sdk/vmux_lsp`".to_string(),
            "crates/product/feature/vmux_editor/Cargo.toml: direct dependency `vmux_artifact` belongs in `crates/sdk/vmux_lsp`".to_string(),
        ]
    );
}

fn collect_manifest_dependencies(source: &str) -> BTreeSet<(String, Option<String>)> {
    let Ok(table) = toml::from_str::<toml::Table>(source) else {
        return BTreeSet::new();
    };
    let mut deps = BTreeSet::new();
    let mut record = |section: &toml::Table| {
        for (name, value) in section {
            let path = value
                .as_table()
                .and_then(|dep| dep.get("path"))
                .and_then(toml::Value::as_str)
                .map(str::to_string);
            deps.insert((name.clone(), path));
        }
    };
    if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
        record(section);
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target_table in targets.values().filter_map(toml::Value::as_table) {
            if let Some(section) = target_table
                .get("dependencies")
                .and_then(toml::Value::as_table)
            {
                record(section);
            }
        }
    }
    deps
}

fn audit_vmux_lsp_manifest(source: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for (name, path) in collect_manifest_dependencies(source) {
        let is_product_path = path.as_deref().is_some_and(|dep_path| {
            Path::new(dep_path)
                .components()
                .any(|c| c.as_os_str() == "product")
        });
        if FORBIDDEN_VMUX_LSP_DEPS.contains(&name.as_str()) || is_product_path {
            violations.push(format!(
                "crates/sdk/vmux_lsp/Cargo.toml: forbidden dependency `{name}`"
            ));
        }
    }
    violations.sort();
    violations
}

fn audit_editor_lsp_entries(entries: &BTreeSet<String>) -> Vec<String> {
    let mut violations = Vec::new();
    for entry in entries {
        if FORBIDDEN_EDITOR_LSP_MODULES.contains(&entry.as_str()) {
            violations.push(format!(
                "crates/product/feature/vmux_editor/src/host/lsp/{entry}: belongs in `crates/sdk/vmux_lsp`"
            ));
        }
    }
    violations.sort();
    violations
}

fn audit_editor_manifest_lsp_deps(source: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for (name, _) in collect_manifest_dependencies(source) {
        if FORBIDDEN_EDITOR_DIRECT_LSP_DEPS.contains(&name.as_str()) {
            violations.push(format!(
                "crates/product/feature/vmux_editor/Cargo.toml: direct dependency `{name}` belongs in `crates/sdk/vmux_lsp`"
            ));
        }
    }
    violations.sort();
    violations
}
