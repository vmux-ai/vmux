use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::{self, Visit};

use super::Workspace;

const UI_GATED_DEPS: &[&str] = &["dioxus", "vmux_layout", "vmux_page", "vmux_ui"];

const ALLOWED_UNCONDITIONAL_FEATURE_UI_DEPS: &[(&str, &str)] = &[
    ("vmux_annotation", "dioxus"),
    ("vmux_annotation", "vmux_ui"),
    ("vmux_command", "dioxus"),
    ("vmux_command", "vmux_ui"),
    ("vmux_container", "dioxus"),
    ("vmux_container", "vmux_page"),
    ("vmux_container", "vmux_ui"),
    ("vmux_gallery", "dioxus"),
    ("vmux_gallery", "vmux_ui"),
    ("vmux_history", "dioxus"),
    ("vmux_history", "vmux_ui"),
    ("vmux_inspector", "dioxus"),
    ("vmux_inspector", "vmux_ui"),
    ("vmux_setting", "dioxus"),
    ("vmux_setting", "vmux_ui"),
    ("vmux_shortcut", "dioxus"),
    ("vmux_shortcut", "vmux_layout"),
    ("vmux_shortcut", "vmux_page"),
    ("vmux_shortcut", "vmux_ui"),
    ("vmux_simulator", "dioxus"),
    ("vmux_simulator", "vmux_layout"),
    ("vmux_simulator", "vmux_page"),
    ("vmux_simulator", "vmux_ui"),
    ("vmux_space", "dioxus"),
    ("vmux_space", "vmux_layout"),
    ("vmux_space", "vmux_page"),
    ("vmux_space", "vmux_ui"),
    ("vmux_start", "dioxus"),
    ("vmux_start", "vmux_layout"),
    ("vmux_start", "vmux_page"),
    ("vmux_start", "vmux_ui"),
    ("vmux_tasks", "dioxus"),
    ("vmux_tasks", "vmux_ui"),
    ("vmux_terminal", "dioxus"),
    ("vmux_terminal", "vmux_layout"),
    ("vmux_terminal", "vmux_page"),
    ("vmux_terminal", "vmux_ui"),
    ("vmux_tool", "dioxus"),
    ("vmux_tool", "vmux_page"),
    ("vmux_tool", "vmux_ui"),
    ("vmux_vault", "dioxus"),
    ("vmux_workflow", "dioxus"),
    ("vmux_workflow", "vmux_ui"),
];

const ALLOWED_HOST_UI_CFG_BUILD_SCRIPTS: &[&str] = &[
    "crates/product/app/vmux_desktop/build.rs",
    "crates/product/feature/vmux_acp/build.rs",
    "crates/product/feature/vmux_annotation/build.rs",
    "crates/product/feature/vmux_command/build.rs",
    "crates/product/feature/vmux_container/build.rs",
    "crates/product/feature/vmux_editor/build.rs",
    "crates/product/feature/vmux_extension/build.rs",
    "crates/product/feature/vmux_gallery/build.rs",
    "crates/product/feature/vmux_history/build.rs",
    "crates/product/feature/vmux_input/build.rs",
    "crates/product/feature/vmux_inspector/build.rs",
    "crates/product/feature/vmux_knowledge/build.rs",
    "crates/product/feature/vmux_layout/build.rs",
    "crates/product/feature/vmux_service/build.rs",
    "crates/product/feature/vmux_session/build.rs",
    "crates/product/feature/vmux_setting/build.rs",
    "crates/product/feature/vmux_shortcut/build.rs",
    "crates/product/feature/vmux_simulator/build.rs",
    "crates/product/feature/vmux_space/build.rs",
    "crates/product/feature/vmux_start/build.rs",
    "crates/product/feature/vmux_tasks/build.rs",
    "crates/product/feature/vmux_team/build.rs",
    "crates/product/feature/vmux_terminal/build.rs",
    "crates/product/feature/vmux_tool/build.rs",
    "crates/product/feature/vmux_vault/build.rs",
    "crates/product/feature/vmux_workflow/build.rs",
    "crates/sdk/vmux_api/build.rs",
    "crates/sdk/vmux_ecs/build.rs",
    "crates/sdk/vmux_feature/build.rs",
    "crates/sdk/vmux_git/build.rs",
    "crates/sdk/vmux_page/build.rs",
    "crates/sdk/vmux_profile/build.rs",
    "crates/sdk/vmux_project/build.rs",
    "crates/sdk/vmux_transport/build.rs",
    "crates/sdk/vmux_ui/build.rs",
];

#[test]
fn feature_crates_keep_ui_page_and_layout_dependencies_optional() {
    let root = Workspace::current().0;
    let actual = collect_unconditional_feature_ui_deps(&root.join("crates/product/feature"));
    let allowed: BTreeSet<(String, String)> = ALLOWED_UNCONDITIONAL_FEATURE_UI_DEPS
        .iter()
        .map(|(crate_name, dep)| ((*crate_name).to_string(), (*dep).to_string()))
        .collect();
    assert_eq!(
        allowed.len(),
        ALLOWED_UNCONDITIONAL_FEATURE_UI_DEPS.len(),
        "ALLOWED_UNCONDITIONAL_FEATURE_UI_DEPS must not contain duplicates"
    );

    let report = evaluate_unconditional_feature_ui_deps(&actual, &allowed);
    assert!(report.is_ok(), "{}", report.unwrap_err());
}

#[test]
fn workspace_build_scripts_do_not_add_custom_host_or_ui_cfg_aliases() {
    let root = Workspace::current().0;
    let actual = collect_host_ui_cfg_build_scripts(&root, &root.join("crates"));
    let allowed: BTreeSet<String> = ALLOWED_HOST_UI_CFG_BUILD_SCRIPTS
        .iter()
        .map(|path| (*path).to_string())
        .collect();
    assert_eq!(
        allowed.len(),
        ALLOWED_HOST_UI_CFG_BUILD_SCRIPTS.len(),
        "ALLOWED_HOST_UI_CFG_BUILD_SCRIPTS must not contain duplicates"
    );

    let report = evaluate_host_ui_cfg_build_scripts(&actual, &allowed);
    assert!(report.is_ok(), "{}", report.unwrap_err());
}

#[test]
fn feature_ui_dep_guard_rejects_unconditional_deps_and_accepts_optional_and_shrunk_sets() {
    let unconditional = r#"
[package]
name = "vmux_sample"

[dependencies]
vmux_ui = { path = "../../../sdk/vmux_ui" }
vmux_page = { path = "../../../sdk/vmux_page", optional = false }
dioxus = "0.7"
renamed_layout = { package = "vmux_layout", path = "../vmux_layout" }

[target.'cfg(any(target_os = "ios", target_os = "macos"))'.dependencies]
dioxus = { workspace = true }
"#;
    let found = manifest_unconditional_ui_deps(unconditional);
    assert_eq!(
        found,
        BTreeSet::from([
            ("vmux_sample".to_string(), "dioxus".to_string()),
            ("vmux_sample".to_string(), "vmux_layout".to_string()),
            ("vmux_sample".to_string(), "vmux_page".to_string()),
            ("vmux_sample".to_string(), "vmux_ui".to_string()),
        ])
    );

    let allowed = BTreeSet::from([
        ("vmux_existing".to_string(), "dioxus".to_string()),
        ("vmux_existing".to_string(), "vmux_ui".to_string()),
    ]);
    let err = evaluate_unconditional_feature_ui_deps(&found, &allowed).unwrap_err();
    assert!(err.contains("vmux_sample: dioxus"), "{err}");
    assert!(err.contains("vmux_sample: vmux_layout"), "{err}");
    assert!(err.contains("vmux_sample: vmux_page"), "{err}");
    assert!(err.contains("vmux_sample: vmux_ui"), "{err}");

    let optional_manifest = r#"
[package]
name = "vmux_clean"

[dependencies]
dioxus = { workspace = true, optional = true }
vmux_ui = { path = "../../../sdk/vmux_ui", optional = true }
vmux_page = { path = "../../../sdk/vmux_page", optional = true }
vmux_layout = { path = "../vmux_layout", optional = true }

[target.'cfg(any(target_os = "ios", target_os = "macos"))'.dependencies]
dioxus = { workspace = true, optional = true }
vmux_ui = { path = "../../../sdk/vmux_ui", optional = true }

[dev-dependencies]
dioxus = { workspace = true }
vmux_ui = { path = "../../../sdk/vmux_ui" }
"#;
    let clean = manifest_unconditional_ui_deps(optional_manifest);
    assert!(clean.is_empty(), "expected no violations, got {clean:?}");
    assert!(evaluate_unconditional_feature_ui_deps(&clean, &allowed).is_ok());

    let shrunk = BTreeSet::from([("vmux_existing".to_string(), "dioxus".to_string())]);
    assert!(evaluate_unconditional_feature_ui_deps(&shrunk, &allowed).is_ok());
}

#[test]
fn build_script_guard_rejects_host_or_ui_aliases_and_accepts_native_linking_and_shrunk_sets() {
    let rustc_cfg_host = r#"
fn main() {
    println!("cargo::rustc-check-cfg=cfg(host)");
    println!("cargo::rustc-cfg=host");
}
"#;
    assert!(build_script_emits_host_or_ui_cfg(rustc_cfg_host));

    let legacy_rustc_cfg_ui = r#"
fn main() {
    println!("cargo:rustc-cfg=ui");
}
"#;
    assert!(build_script_emits_host_or_ui_cfg(legacy_rustc_cfg_ui));

    let cfg_aliases_host = r#"
fn main() {
    cfg_aliases::cfg_aliases! {
        host: { not(target_os = "ios") },
    }
}
"#;
    assert!(build_script_emits_host_or_ui_cfg(cfg_aliases_host));

    let cfg_aliases_ui = r#"
use cfg_aliases::cfg_aliases;

fn main() {
    cfg_aliases! {
        ui: { any(target_os = "ios", target_os = "macos") },
    }
}
"#;
    assert!(build_script_emits_host_or_ui_cfg(cfg_aliases_ui));

    let native_linking = r#"
fn main() {
    println!("cargo::rustc-link-lib=framework=AppKit");
    println!("cargo::rustc-check-cfg=cfg(native_host)");
    println!("cargo::rustc-cfg=native_host");
    println!("cargo::rustc-cfg=ui_kit");
    cfg_aliases::cfg_aliases! {
        unix_like: { unix },
    }
}
"#;
    assert!(!build_script_emits_host_or_ui_cfg(native_linking));

    let allowed = BTreeSet::from([
        "crates/product/feature/vmux_a/build.rs".to_string(),
        "crates/product/feature/vmux_b/build.rs".to_string(),
    ]);

    let regressed = BTreeSet::from([
        "crates/product/feature/vmux_a/build.rs".to_string(),
        "crates/product/feature/vmux_b/build.rs".to_string(),
        "crates/product/feature/vmux_new/build.rs".to_string(),
    ]);
    let err = evaluate_host_ui_cfg_build_scripts(&regressed, &allowed).unwrap_err();
    assert!(
        err.contains("crates/product/feature/vmux_new/build.rs"),
        "{err}"
    );

    let shrunk = BTreeSet::from(["crates/product/feature/vmux_a/build.rs".to_string()]);
    assert!(evaluate_host_ui_cfg_build_scripts(&shrunk, &allowed).is_ok());
}

fn evaluate_unconditional_feature_ui_deps(
    actual: &BTreeSet<(String, String)>,
    allowed: &BTreeSet<(String, String)>,
) -> Result<(), String> {
    let unexpected: Vec<String> = actual
        .difference(allowed)
        .map(|(crate_name, dep)| format!("{crate_name}: {dep}"))
        .collect();
    if unexpected.is_empty() {
        return Ok(());
    }
    Err(format!(
        "feature crates must declare dioxus, vmux_ui, vmux_page, and vmux_layout dependencies as `optional = true` (gated behind explicit Cargo features):\n{}",
        unexpected.join("\n")
    ))
}

fn evaluate_host_ui_cfg_build_scripts(
    actual: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
) -> Result<(), String> {
    let unexpected: Vec<&str> = actual.difference(allowed).map(String::as_str).collect();
    if unexpected.is_empty() {
        return Ok(());
    }
    Err(format!(
        "do not add custom `build.rs` scripts emitting `cfg(host)` or `cfg(ui)` aliases; use standard Cargo features (`#[cfg(feature = \"...\")]`) instead:\n{}",
        unexpected.join("\n")
    ))
}

fn collect_unconditional_feature_ui_deps(feature_dir: &Path) -> BTreeSet<(String, String)> {
    let mut deps = BTreeSet::new();
    let Ok(entries) = fs::read_dir(feature_dir) else {
        return deps;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("Cargo.toml");
        let Ok(content) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        deps.extend(manifest_unconditional_ui_deps(&content));
    }
    deps
}

fn manifest_unconditional_ui_deps(content: &str) -> BTreeSet<(String, String)> {
    let mut violations = BTreeSet::new();
    let Ok(value) = toml::from_str::<toml::Value>(content) else {
        return violations;
    };
    let Some(crate_name) = value
        .get("package")
        .and_then(|pkg| pkg.get("name"))
        .and_then(toml::Value::as_str)
    else {
        return violations;
    };
    if let Some(table) = value.get("dependencies").and_then(toml::Value::as_table) {
        collect_table_unconditional_ui_deps(crate_name, table, &mut violations);
    }
    if let Some(targets) = value.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            if let Some(table) = target.get("dependencies").and_then(toml::Value::as_table) {
                collect_table_unconditional_ui_deps(crate_name, table, &mut violations);
            }
        }
    }
    violations
}

fn collect_table_unconditional_ui_deps(
    crate_name: &str,
    table: &toml::map::Map<String, toml::Value>,
    out: &mut BTreeSet<(String, String)>,
) {
    for (key, spec) in table {
        let dep_name = spec
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(key.as_str());
        if dep_name == crate_name || !UI_GATED_DEPS.contains(&dep_name) {
            continue;
        }
        let is_optional = spec
            .get("optional")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        if !is_optional {
            out.insert((crate_name.to_string(), dep_name.to_string()));
        }
    }
}

fn collect_host_ui_cfg_build_scripts(root: &Path, dir: &Path) -> BTreeSet<String> {
    let mut scripts = BTreeSet::new();
    visit_build_scripts(root, dir, &mut scripts);
    scripts
}

fn visit_build_scripts(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "node_modules") {
                continue;
            }
            visit_build_scripts(root, &path, out);
            continue;
        }
        if name != "build.rs" {
            continue;
        }
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        if build_script_emits_host_or_ui_cfg(&source) {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel);
        }
    }
}

fn build_script_emits_host_or_ui_cfg(source: &str) -> bool {
    if contains_cfg_directive(source, "rustc-cfg=host")
        || contains_cfg_directive(source, "rustc-cfg=ui")
    {
        return true;
    }
    let Ok(file) = syn::parse_file(source) else {
        return false;
    };
    let mut audit = CfgAliasesAudit::default();
    audit.visit_file(&file);
    audit.found_host_or_ui
}

fn contains_cfg_directive(source: &str, needle: &str) -> bool {
    let bytes = source.as_bytes();
    let mut offset = 0;
    while let Some(pos) = source[offset..].find(needle) {
        let end = offset + pos + needle.len();
        let next_is_ident = bytes
            .get(end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
        if !next_is_ident {
            return true;
        }
        offset = end;
    }
    false
}

#[derive(Default)]
struct CfgAliasesAudit {
    found_host_or_ui: bool,
}

impl<'ast> Visit<'ast> for CfgAliasesAudit {
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "cfg_aliases")
            && cfg_aliases_tokens_define_host_or_ui(mac.tokens.clone())
        {
            self.found_host_or_ui = true;
        }
        visit::visit_macro(self, mac);
    }
}

fn cfg_aliases_tokens_define_host_or_ui(tokens: TokenStream) -> bool {
    let mut iter = tokens.into_iter().peekable();
    while let Some(tree) = iter.next() {
        if let TokenTree::Ident(ident) = tree
            && (ident == "host" || ident == "ui")
            && matches!(iter.peek(), Some(TokenTree::Punct(punct)) if punct.as_char() == ':')
        {
            return true;
        }
    }
    false
}
