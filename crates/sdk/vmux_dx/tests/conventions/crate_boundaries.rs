use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{ExprMacro, ExprStruct, ImplItemFn, Item, ItemFn, UseTree, Visibility};

use super::{Workspace, cfg_test, test_source, walk};

const HOST_ONLY_CRATES_FORBIDDING_VMUX_UI: &[&str] = &[
    "vmux_account",
    "vmux_acp",
    "vmux_bookmark",
    "vmux_cli",
    "vmux_desktop",
    "vmux_extension",
    "vmux_input",
    "vmux_knowledge",
    "vmux_lsp",
    "vmux_process",
    "vmux_service",
    "vmux_vm",
];

const FORBIDDEN_VMUX_ECS_WIDGET_MODULES: &[&str] = &[
    "accordion",
    "checkbox_group",
    "combobox",
    "date_picker",
    "dialog_stack",
    "form",
    "kanban",
    "menu_state",
    "number_field",
    "otp",
    "pagination",
    "palette",
    "popover",
    "radio",
    "roving",
    "slider",
    "split",
    "table",
    "tabs",
    "toast",
    "toggle_group",
    "tree",
];

const FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_MODULES: &[&str] = &[
    "cache",
    "cache_document",
    "clock",
    "experiment",
    "flag",
    "http",
    "inspection",
    "runtime",
    "snapshot",
    "storage",
];

const FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES: &[&str] =
    &["DevelopmentOverride", "ReleaseProvider"];

const FORBIDDEN_VMUX_FEATURE_INLINE_MODS: &[&str] = &["experiment", "flag"];

#[test]
fn workspace_crates_respect_dependency_direction_boundaries() {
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
        violations.extend(audit_crate_boundaries(&rel, &manifest_source));
    }

    assert!(
        violations.is_empty(),
        "crate dependency-direction boundary violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_ecs_does_not_contain_ui_widget_state_modules() {
    let root = Workspace::current().0;
    let src_dir = root.join("crates/sdk/vmux_ecs/src");
    let violations = audit_vmux_ecs_widget_modules(&src_dir);
    assert!(
        violations.is_empty(),
        "UI widget ECS state machines belong in `crates/sdk/vmux_ui/src/widgets/`, not `crates/sdk/vmux_ecs/src/`:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_ecs_widget_module_guard_rejects_widget_state_files_and_dirs() {
    let names = BTreeSet::from([
        "component.rs".to_string(),
        "toast.rs".to_string(),
        "slider".to_string(),
        "date_picker.rs".to_string(),
    ]);
    assert_eq!(
        audit_vmux_ecs_widget_module_names(&names),
        vec![
            "crates/sdk/vmux_ecs/src/date_picker.rs: UI widget state module must live in `crates/sdk/vmux_ui/src/widgets/`".to_string(),
            "crates/sdk/vmux_ecs/src/slider: UI widget state module must live in `crates/sdk/vmux_ui/src/widgets/`".to_string(),
            "crates/sdk/vmux_ecs/src/toast.rs: UI widget state module must live in `crates/sdk/vmux_ui/src/widgets/`".to_string(),
        ]
    );
}

#[test]
fn vmux_feature_does_not_contain_flag_or_experiment_runtime_modules() {
    let root = Workspace::current().0;
    let feature_src = root.join("crates/sdk/vmux_feature/src");
    let violations = audit_vmux_feature_flag_runtime_modules(&feature_src);
    assert!(
        violations.is_empty(),
        "feature-flag and experiment evaluation runtime belongs in `crates/sdk/vmux_flag/src/`, not `crates/sdk/vmux_feature/src/`:\n{}",
        violations.join("\n")
    );
    let flag_src = root.join("crates/sdk/vmux_flag/src");
    for required in [
        "flag.rs",
        "runtime.rs",
        "experiment.rs",
        "cache.rs",
        "http.rs",
        "inspection.rs",
        "snapshot.rs",
        "clock.rs",
    ] {
        assert!(
            flag_src.join(required).is_file(),
            "expected `crates/sdk/vmux_flag/src/{required}` to own flag/experiment runtime"
        );
    }
}

#[test]
fn vmux_feature_flag_runtime_guard_rejects_flag_runtime_files_and_dirs() {
    let names = BTreeSet::from([
        "manifest.rs".to_string(),
        "flag.rs".to_string(),
        "experiment.rs".to_string(),
        "runtime".to_string(),
        "inspection.rs".to_string(),
        "cache".to_string(),
        "flag_gate.rs".to_string(),
    ]);
    assert_eq!(
        audit_vmux_feature_flag_runtime_module_names(&names),
        vec![
            "crates/sdk/vmux_feature/src/cache: flag/experiment runtime module must live in `crates/sdk/vmux_flag/src/`".to_string(),
            "crates/sdk/vmux_feature/src/experiment.rs: flag/experiment runtime module must live in `crates/sdk/vmux_flag/src/`".to_string(),
            "crates/sdk/vmux_feature/src/flag.rs: flag/experiment runtime module must live in `crates/sdk/vmux_flag/src/`".to_string(),
            "crates/sdk/vmux_feature/src/inspection.rs: flag/experiment runtime module must live in `crates/sdk/vmux_flag/src/`".to_string(),
            "crates/sdk/vmux_feature/src/runtime: flag/experiment runtime module must live in `crates/sdk/vmux_flag/src/`".to_string(),
        ]
    );
}

#[test]
fn vmux_feature_does_not_declare_flag_or_experiment_evaluation_runtime() {
    let root = Workspace::current().0;
    let feature_src = root.join("crates/sdk/vmux_feature/src");
    let mut violations = Vec::new();
    walk(&feature_src, &mut |path, source| {
        if test_source(path) {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        for hit in collect_forbidden_flag_runtime_items(&file.items) {
            violations.push(format!("{rel}: {hit}"));
        }
    });
    assert!(
        violations.is_empty(),
        "flag/experiment runtime symbols (`ReleaseProvider`, `DevelopmentOverride`, `mod flag`, `mod experiment`) belong exclusively in `crates/sdk/vmux_flag`:\n{}",
        violations.join("\n")
    );

    let flag_runtime = std::fs::read_to_string(root.join("crates/sdk/vmux_flag/src/runtime.rs"))
        .expect("read crates/sdk/vmux_flag/src/runtime.rs");
    let flag_file = syn::parse_file(&flag_runtime).expect("parse vmux_flag/src/runtime.rs");
    let declared = collect_declared_type_names(&flag_file.items);
    for required in FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES {
        assert!(
            declared.contains(*required),
            "expected `crates/sdk/vmux_flag/src/runtime.rs` to declare `{required}`"
        );
    }
}

#[test]
fn vmux_feature_flag_runtime_ast_guard_catches_leaked_types_and_modules() {
    let bad = syn::parse_file(
        r#"
        pub use vmux_flag::ReleaseProvider;
        pub struct DevelopmentOverride(pub bool);
        mod flag {}
        mod experiment;
        #[cfg(test)]
        mod tests {
            struct ReleaseProvider;
        }
    "#,
    )
    .unwrap();
    let hits = collect_forbidden_flag_runtime_items(&bad.items);
    assert_eq!(
        hits,
        vec![
            "re-export `ReleaseProvider`".to_string(),
            "type `DevelopmentOverride`".to_string(),
            "mod `flag`".to_string(),
            "mod `experiment`".to_string(),
        ]
    );

    let clean = syn::parse_file(
        r#"
        pub mod flag_gate;
        pub struct ManifestFlagDefinition;
    "#,
    )
    .unwrap();
    assert!(collect_forbidden_flag_runtime_items(&clean.items).is_empty());
}

#[test]
fn mcp_disclosure_loads_meta_tools_declaratively_from_feature_manifest() {
    let root = Workspace::current().0;
    let disclosure_path = root.join("crates/sdk/vmux_mcp/src/disclosure.rs");
    let source = std::fs::read_to_string(&disclosure_path).expect("read disclosure.rs");
    let violations = audit_declarative_disclosure_source(&source);
    assert!(
        violations.is_empty(),
        "crates/sdk/vmux_mcp/src/disclosure.rs must load MCP meta-tool definitions from vmux.ron instead of hardcoding inline schemas:\n{}",
        violations.join("\n")
    );
}

#[test]
fn crate_boundary_audit_catches_forbidden_edges() {
    let feature_with_mcp = r#"
[package]
name = "vmux_sample"

[dependencies]
vmux_mcp = { path = "../../../sdk/vmux_mcp" }
vmux_history = { path = "../vmux_history" }
"#;
    assert_eq!(
        audit_crate_boundaries(
            "crates/product/feature/vmux_sample/Cargo.toml",
            feature_with_mcp
        ),
        vec![
            "crates/product/feature/vmux_sample/Cargo.toml: feature crate must not depend on `vmux_mcp`".to_string(),
            "crates/product/feature/vmux_sample/Cargo.toml: feature crate must not depend on `vmux_history`".to_string(),
        ]
    );

    let browser_manifest = r#"
[package]
name = "vmux_browser"

[dependencies]
vmux_terminal = { path = "../feature/vmux_terminal" }
vmux_editor = { path = "../feature/vmux_editor" }
vmux_start = { path = "../feature/vmux_start" }
vmux_history = { path = "../feature/vmux_history" }
"#;
    assert_eq!(
        audit_crate_boundaries("crates/product/vmux_browser/Cargo.toml", browser_manifest),
        vec![
            "crates/product/vmux_browser/Cargo.toml: `vmux_browser` must not depend on `vmux_editor`".to_string(),
            "crates/product/vmux_browser/Cargo.toml: `vmux_browser` must not depend on `vmux_history`".to_string(),
            "crates/product/vmux_browser/Cargo.toml: `vmux_browser` must not depend on `vmux_start`".to_string(),
            "crates/product/vmux_browser/Cargo.toml: `vmux_browser` must not depend on `vmux_terminal`".to_string(),
        ]
    );

    let desktop_manifest = r#"
[package]
name = "vmux_desktop"

[dependencies]
vmux_team = { path = "../../feature/vmux_team" }
vmux_git = { path = "../../../sdk/vmux_git" }
vmux_terminal = { path = "../../feature/vmux_terminal" }
vmux_ui = { path = "../../../sdk/vmux_ui" }
"#;
    assert_eq!(
        audit_crate_boundaries(
            "crates/product/app/vmux_desktop/Cargo.toml",
            desktop_manifest
        ),
        vec![
            "crates/product/app/vmux_desktop/Cargo.toml: `vmux_desktop` must not depend on `vmux_git`".to_string(),
            "crates/product/app/vmux_desktop/Cargo.toml: `vmux_desktop` must not depend on `vmux_team`".to_string(),
            "crates/product/app/vmux_desktop/Cargo.toml: `vmux_desktop` must not depend on `vmux_terminal`".to_string(),
            "crates/product/app/vmux_desktop/Cargo.toml: host-only crate `vmux_desktop` must not depend on `vmux_ui` (use `vmux_i18n` for localization)".to_string(),
        ]
    );

    let host_only_with_ui = r#"
[package]
name = "vmux_service"

[dependencies]
vmux_ui = { path = "../../../sdk/vmux_ui" }
"#;
    assert_eq!(
        audit_crate_boundaries(
            "crates/product/feature/vmux_service/Cargo.toml",
            host_only_with_ui
        ),
        vec![
            "crates/product/feature/vmux_service/Cargo.toml: host-only crate `vmux_service` must not depend on `vmux_ui` (use `vmux_i18n` for localization)".to_string(),
        ]
    );

    let host_only_with_i18n = r#"
[package]
name = "vmux_acp"

[dependencies]
vmux_i18n = { path = "../../../sdk/vmux_i18n" }
"#;
    assert!(
        audit_crate_boundaries(
            "crates/product/feature/vmux_acp/Cargo.toml",
            host_only_with_i18n
        )
        .is_empty()
    );

    let tool_manifest = r#"
[package]
name = "vmux_tool"

[dependencies]
vmux_artifact = { path = "../vmux_artifact" }
vmux_http = { path = "../vmux_http" }
vmux_page = { path = "../vmux_page" }
vmux_runner = { path = "../vmux_runner" }
vmux_ui = { path = "../vmux_ui" }
"#;
    assert_eq!(
        audit_crate_boundaries("crates/sdk/vmux_tool/Cargo.toml", tool_manifest),
        vec![
            "crates/sdk/vmux_tool/Cargo.toml: `vmux_tool` must not depend on `vmux_artifact`"
                .to_string(),
            "crates/sdk/vmux_tool/Cargo.toml: `vmux_tool` must not depend on `vmux_http`"
                .to_string(),
            "crates/sdk/vmux_tool/Cargo.toml: `vmux_tool` must not depend on `vmux_page`"
                .to_string(),
            "crates/sdk/vmux_tool/Cargo.toml: `vmux_tool` must not depend on `vmux_runner`"
                .to_string(),
            "crates/sdk/vmux_tool/Cargo.toml: `vmux_tool` must not depend on `vmux_ui`".to_string(),
        ]
    );

    let ui_with_syntax = r#"
[package]
name = "vmux_ui"

[dependencies]
syntect = "5"
two-face = "0.5"
vmux_syntax = { path = "../vmux_syntax" }
"#;
    assert_eq!(
        audit_crate_boundaries("crates/sdk/vmux_ui/Cargo.toml", ui_with_syntax),
        vec![
            "crates/sdk/vmux_ui/Cargo.toml: `vmux_ui` must not depend on `syntect` (use `vmux_syntax`)"
                .to_string(),
            "crates/sdk/vmux_ui/Cargo.toml: `vmux_ui` must not depend on `two-face` (use `vmux_syntax`)"
                .to_string(),
            "crates/sdk/vmux_ui/Cargo.toml: `vmux_ui` must not depend on `vmux_syntax` (use `vmux_syntax`)"
                .to_string(),
        ]
    );

    let ui_with_unconditional_dioxus = r#"
[package]
name = "vmux_ui"

[dependencies]
dioxus = "0.7"
vmux_i18n = { path = "../vmux_i18n" }
vmux_widget = { path = "../vmux_widget" }
"#;
    assert_eq!(
        audit_crate_boundaries("crates/sdk/vmux_ui/Cargo.toml", ui_with_unconditional_dioxus),
        vec![
            "crates/sdk/vmux_ui/Cargo.toml: `vmux_ui` must not depend on retired `vmux_widget`"
                .to_string(),
            "crates/sdk/vmux_ui/Cargo.toml: `vmux_ui` must keep `dioxus` optional = true so --no-default-features stays pure Bevy ECS"
                .to_string(),
            "crates/sdk/vmux_ui/Cargo.toml: `vmux_ui` must keep `vmux_i18n` optional = true so --no-default-features stays pure Bevy ECS"
                .to_string(),
        ]
    );

    let ui_with_optional_dioxus = r#"
[package]
name = "vmux_ui"

[dependencies]
bevy_app = "0.20"
bevy_ecs = "0.20"
dioxus = { version = "0.7", optional = true }
vmux_ecs = { path = "../vmux_ecs" }
vmux_i18n = { path = "../vmux_i18n", optional = true }
"#;
    assert!(
        audit_crate_boundaries("crates/sdk/vmux_ui/Cargo.toml", ui_with_optional_dioxus).is_empty()
    );
}

#[test]
fn disclosure_guard_rejects_inline_tool_definition_json_schemas() {
    let bad_vec = r#"
fn meta_tools() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "vmux_list_tools".into(),
        description: "List".into(),
        input_schema: JsonSchema::try_from(json!({ "type": "object", "properties": {} })).unwrap(),
        disclosure: ToolDisclosure::Eager,
        group: "meta".into(),
    }]
}
"#;
    assert!(!audit_declarative_disclosure_source(bad_vec).is_empty());

    let bad_helper = r#"
impl DisclosureCatalog<'_, '_> {
    fn meta_tools() -> Vec<ToolDefinition> {
        vec![Self::meta_tool("vmux_list_tools", "List", json!({ "type": "object" }))]
    }
}
"#;
    assert!(!audit_declarative_disclosure_source(bad_helper).is_empty());

    let good = r#"
fn meta_tools() -> Vec<ToolDefinition> {
    crate::Feature::MANIFEST.manifest()
        .tools
        .iter()
        .map(ToolDefinition::from)
        .collect()
}
"#;
    assert!(audit_declarative_disclosure_source(good).is_empty());
}

fn collect_forbidden_flag_runtime_items(items: &[Item]) -> Vec<String> {
    let mut found = Vec::new();
    for item in items {
        match item {
            Item::Struct(node) if !cfg_test(&node.attrs) => {
                let name = node.ident.to_string();
                if FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES.contains(&name.as_str()) {
                    found.push(format!("type `{name}`"));
                }
            }
            Item::Enum(node) if !cfg_test(&node.attrs) => {
                let name = node.ident.to_string();
                if FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES.contains(&name.as_str()) {
                    found.push(format!("type `{name}`"));
                }
            }
            Item::Trait(node) if !cfg_test(&node.attrs) => {
                let name = node.ident.to_string();
                if FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES.contains(&name.as_str()) {
                    found.push(format!("type `{name}`"));
                }
            }
            Item::Type(node) if !cfg_test(&node.attrs) => {
                let name = node.ident.to_string();
                if FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES.contains(&name.as_str()) {
                    found.push(format!("type `{name}`"));
                }
            }
            Item::Use(node)
                if !cfg_test(&node.attrs) && !matches!(node.vis, Visibility::Inherited) =>
            {
                collect_forbidden_use_tree(&node.tree, &mut found);
            }
            Item::Mod(node) if !cfg_test(&node.attrs) => {
                let name = node.ident.to_string();
                if FORBIDDEN_VMUX_FEATURE_INLINE_MODS.contains(&name.as_str()) {
                    found.push(format!("mod `{name}`"));
                }
                if let Some((_, nested)) = &node.content {
                    found.extend(collect_forbidden_flag_runtime_items(nested));
                }
            }
            _ => {}
        }
    }
    found
}

fn collect_forbidden_use_tree(tree: &UseTree, found: &mut Vec<String>) {
    match tree {
        UseTree::Path(path) => collect_forbidden_use_tree(&path.tree, found),
        UseTree::Name(name) => {
            let ident = name.ident.to_string();
            if FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES.contains(&ident.as_str()) {
                found.push(format!("re-export `{ident}`"));
            }
        }
        UseTree::Rename(rename) => {
            let ident = rename.ident.to_string();
            let alias = rename.rename.to_string();
            if FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES.contains(&ident.as_str())
                || FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_TYPES.contains(&alias.as_str())
            {
                found.push(format!("re-export `{ident} as {alias}`"));
            }
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_forbidden_use_tree(item, found);
            }
        }
        UseTree::Glob(_) => {}
    }
}

fn collect_declared_type_names(items: &[Item]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in items {
        match item {
            Item::Struct(node) if !cfg_test(&node.attrs) => {
                names.insert(node.ident.to_string());
            }
            Item::Enum(node) if !cfg_test(&node.attrs) => {
                names.insert(node.ident.to_string());
            }
            Item::Mod(node) if !cfg_test(&node.attrs) => {
                if let Some((_, nested)) = &node.content {
                    names.extend(collect_declared_type_names(nested));
                }
            }
            _ => {}
        }
    }
    names
}

fn audit_vmux_feature_flag_runtime_modules(src_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(src_dir) else {
        return vec![format!("missing {}", src_dir.display())];
    };
    let mut names = BTreeSet::new();
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            names.insert(name.to_string());
        }
    }
    audit_vmux_feature_flag_runtime_module_names(&names)
}

fn audit_vmux_feature_flag_runtime_module_names(names: &BTreeSet<String>) -> Vec<String> {
    let mut violations = Vec::new();
    for name in names {
        let stem = name.strip_suffix(".rs").unwrap_or(name.as_str());
        if FORBIDDEN_VMUX_FEATURE_FLAG_RUNTIME_MODULES.contains(&stem) {
            violations.push(format!(
                "crates/sdk/vmux_feature/src/{name}: flag/experiment runtime module must live in `crates/sdk/vmux_flag/src/`"
            ));
        }
    }
    violations
}

fn audit_vmux_ecs_widget_modules(src_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(src_dir) else {
        return vec![format!("missing {}", src_dir.display())];
    };
    let mut names = BTreeSet::new();
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            names.insert(name.to_string());
        }
    }
    audit_vmux_ecs_widget_module_names(&names)
}

fn audit_vmux_ecs_widget_module_names(names: &BTreeSet<String>) -> Vec<String> {
    let mut violations = Vec::new();
    for name in names {
        let stem = name.strip_suffix(".rs").unwrap_or(name.as_str());
        if FORBIDDEN_VMUX_ECS_WIDGET_MODULES.contains(&stem) {
            violations.push(format!(
                "crates/sdk/vmux_ecs/src/{name}: UI widget state module must live in `crates/sdk/vmux_ui/src/widgets/`"
            ));
        }
    }
    violations
}

fn audit_crate_boundaries(rel: &str, manifest_source: &str) -> Vec<String> {
    let Ok(table) = toml::from_str::<toml::Table>(manifest_source) else {
        return Vec::new();
    };
    let crate_name = table
        .get("package")
        .and_then(toml::Value::as_table)
        .and_then(|pkg| pkg.get("name"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    let deps = direct_dependencies(&table);
    let mut violations = Vec::new();

    if rel.starts_with("crates/product/feature/") {
        if deps.contains("vmux_mcp") {
            violations.push(format!(
                "{rel}: feature crate must not depend on `vmux_mcp`"
            ));
        }
        if crate_name != "vmux_history" && deps.contains("vmux_history") {
            violations.push(format!(
                "{rel}: feature crate must not depend on `vmux_history`"
            ));
        }
    }

    if crate_name == "vmux_browser" {
        for forbidden in ["vmux_editor", "vmux_history", "vmux_start", "vmux_terminal"] {
            if deps.contains(forbidden) {
                violations.push(format!(
                    "{rel}: `vmux_browser` must not depend on `{forbidden}`"
                ));
            }
        }
    }

    if crate_name == "vmux_desktop" {
        for forbidden in ["vmux_git", "vmux_team", "vmux_terminal"] {
            if deps.contains(forbidden) {
                violations.push(format!(
                    "{rel}: `vmux_desktop` must not depend on `{forbidden}`"
                ));
            }
        }
    }

    if HOST_ONLY_CRATES_FORBIDDING_VMUX_UI.contains(&crate_name) && deps.contains("vmux_ui") {
        violations.push(format!(
            "{rel}: host-only crate `{crate_name}` must not depend on `vmux_ui` (use `vmux_i18n` for localization)"
        ));
    }

    if crate_name == "vmux_tool" {
        for forbidden in [
            "vmux_artifact",
            "vmux_http",
            "vmux_page",
            "vmux_runner",
            "vmux_ui",
        ] {
            if deps.contains(forbidden) {
                violations.push(format!(
                    "{rel}: `vmux_tool` must not depend on `{forbidden}`"
                ));
            }
        }
    }

    if crate_name == "vmux_ui" {
        for forbidden in ["syntect", "two-face", "vmux_syntax"] {
            if deps.contains(forbidden) {
                violations.push(format!(
                    "{rel}: `vmux_ui` must not depend on `{forbidden}` (use `vmux_syntax`)"
                ));
            }
        }
        if deps.contains("vmux_widget") {
            violations.push(format!(
                "{rel}: `vmux_ui` must not depend on retired `vmux_widget`"
            ));
        }
        let unconditional = unconditional_dependencies(&table);
        for optional_only in ["dioxus", "vmux_api", "vmux_i18n", "vmux_markdown"] {
            if unconditional.contains(optional_only) {
                violations.push(format!(
                    "{rel}: `vmux_ui` must keep `{optional_only}` optional = true so --no-default-features stays pure Bevy ECS"
                ));
            }
        }
    }

    violations
}

fn unconditional_dependencies(table: &toml::Table) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    let collect = |section: &toml::Table, out: &mut BTreeSet<String>| {
        for (key, value) in section {
            let is_optional = value
                .as_table()
                .and_then(|dep| dep.get("optional"))
                .and_then(toml::Value::as_bool)
                .unwrap_or(false);
            if !is_optional {
                out.insert(key.clone());
            }
        }
    };
    if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
        collect(section, &mut deps);
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target_table in targets.values().filter_map(toml::Value::as_table) {
            if let Some(section) = target_table
                .get("dependencies")
                .and_then(toml::Value::as_table)
            {
                collect(section, &mut deps);
            }
        }
    }
    deps
}

fn direct_dependencies(table: &toml::Table) -> BTreeSet<String> {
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
    deps
}

#[derive(Default)]
struct InlineToolSchemaAudit {
    in_meta_fn: bool,
    violations: Vec<String>,
}

impl<'ast> Visit<'ast> for InlineToolSchemaAudit {
    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        let prev = self.in_meta_fn;
        let name = func.sig.ident.to_string();
        if name == "meta_tools" || name == "meta_tool" {
            self.in_meta_fn = true;
        }
        visit::visit_item_fn(self, func);
        self.in_meta_fn = prev;
    }

    fn visit_impl_item_fn(&mut self, func: &'ast ImplItemFn) {
        let prev = self.in_meta_fn;
        let name = func.sig.ident.to_string();
        if name == "meta_tools" || name == "meta_tool" {
            self.in_meta_fn = true;
        }
        visit::visit_impl_item_fn(self, func);
        self.in_meta_fn = prev;
    }

    fn visit_expr_struct(&mut self, expr: &'ast ExprStruct) {
        let is_tool_def = expr
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "ToolDefinition");
        if is_tool_def {
            if self.in_meta_fn {
                self.violations.push(
                    "hardcoded ToolDefinition literal inside meta_tools; load definitions from vmux.ron".to_string(),
                );
            }
            let mut finder = InlineJsonSchemaFinder::default();
            finder.visit_expr_struct(expr);
            if finder.found_json_macro {
                self.violations.push(
                    "hardcoded ToolDefinition literal with inline json! schema found; declare tool schemas in vmux.ron".to_string(),
                );
            }
        }
        visit::visit_expr_struct(self, expr);
    }

    fn visit_expr_macro(&mut self, expr: &'ast ExprMacro) {
        let is_json = expr
            .mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "json");
        let tokens = expr.mac.tokens.to_string();
        if self.in_meta_fn {
            if is_json || tokens.contains("json !") || tokens.contains("json!") {
                self.violations.push(
                    "inline json! schema inside meta_tools; declare tool schemas in vmux.ron"
                        .to_string(),
                );
            }
            if tokens.contains("ToolDefinition") {
                self.violations.push(
                    "hardcoded ToolDefinition literal inside meta_tools; load definitions from vmux.ron"
                        .to_string(),
                );
            }
        } else if tokens.contains("ToolDefinition")
            && (tokens.contains("json !") || tokens.contains("json!"))
        {
            self.violations.push(
                "hardcoded ToolDefinition literal with inline json! schema found; declare tool schemas in vmux.ron"
                    .to_string(),
            );
        }
        visit::visit_expr_macro(self, expr);
    }
}

#[derive(Default)]
struct InlineJsonSchemaFinder {
    found_json_macro: bool,
}

impl<'ast> Visit<'ast> for InlineJsonSchemaFinder {
    fn visit_expr_macro(&mut self, expr: &'ast ExprMacro) {
        if expr
            .mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "json")
        {
            self.found_json_macro = true;
        }
        visit::visit_expr_macro(self, expr);
    }
}

fn audit_declarative_disclosure_source(source: &str) -> Vec<String> {
    let Ok(file) = syn::parse_file(source) else {
        return vec!["failed to parse disclosure.rs".to_string()];
    };
    let mut audit = InlineToolSchemaAudit::default();
    audit.visit_file(&file);
    audit.violations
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
