use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use syn::visit::{self, Visit};
use syn::{ExprMacro, ExprStruct, ImplItemFn, ItemFn};

use super::Workspace;

const FEATURE_SIBLING_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/feature_sibling_deps.baseline";

const HOST_ONLY_CRATES_FORBIDDING_VMUX_UI: &[&str] = &[
    "vmux_account",
    "vmux_acp",
    "vmux_bookmark",
    "vmux_cli",
    "vmux_desktop",
    "vmux_extension",
    "vmux_input",
    "vmux_knowledge",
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
    }

    violations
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FeatureSiblingDepKind {
    Optional,
    Required,
}

impl FeatureSiblingDepKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Optional => "optional",
            Self::Required => "required",
        }
    }

    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Required, _) | (_, Self::Required) => Self::Required,
            (Self::Optional, Self::Optional) => Self::Optional,
        }
    }
}

#[test]
fn feature_crates_do_not_add_or_retain_stale_sibling_dependencies() {
    let root = Workspace::current().0;
    let baseline_path = root.join(FEATURE_SIBLING_BASELINE_REL_PATH);
    let baseline_text = std::fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_feature_sibling_baseline(&baseline_text)
        .expect("valid feature_sibling_deps.baseline");
    let current = collect_feature_sibling_deps(&root);
    let required_edges: Vec<String> = current
        .iter()
        .filter(|(_, kind)| **kind == FeatureSiblingDepKind::Required)
        .map(|((source, target), _)| format!("{source} -> {target} (required)"))
        .collect();
    assert!(
        required_edges.is_empty(),
        "required sibling feature dependencies under crates/product/feature/* are permanently forbidden (VMX-1001):\n{}",
        required_edges.join("\n")
    );
    let violations = evaluate_feature_sibling_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "feature crates under crates/product/feature/* must not add new sibling feature runtime dependencies, upgrade optional edges to required, or retain stale entries in {FEATURE_SIBLING_BASELINE_REL_PATH} (VMX-1001):\n{}",
        violations.join("\n")
    );
}

#[test]
fn feature_sibling_deps_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(FEATURE_SIBLING_BASELINE_REL_PATH);
    let current_text = std::fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current =
        parse_feature_sibling_baseline(&current_text).expect("valid feature_sibling_deps.baseline");
    let required_baseline: Vec<String> = current
        .iter()
        .filter(|(_, kind)| **kind == FeatureSiblingDepKind::Required)
        .map(|((source, target), _)| format!("{source}|{target}|required"))
        .collect();
    assert!(
        required_baseline.is_empty(),
        "{FEATURE_SIBLING_BASELINE_REL_PATH} is permanently locked at 0 `|required` entries (VMX-1001):\n{}",
        required_baseline.join("\n")
    );

    if let Some(base_text) = load_base_file(&root, FEATURE_SIBLING_BASELINE_REL_PATH) {
        let base = parse_feature_sibling_baseline(&base_text)
            .expect("valid base feature_sibling_deps.baseline");
        let added = evaluate_feature_sibling_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or upgrade entries in {FEATURE_SIBLING_BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn feature_sibling_deps_extraction_handles_dependencies_targets_optional_and_renames() {
    let mut manifests = BTreeMap::from([(
        "vmux_alpha".to_string(),
        r#"
[package]
name = "vmux_alpha"

[dependencies]
vmux_beta = { path = "../vmux_beta" }
vmux_gamma = { path = "../vmux_gamma", optional = true }
delta_alias = { package = "vmux_delta", path = "../vmux_delta", optional = true }
vmux_alpha = { path = "." }
vmux_ecs = { path = "../../../sdk/vmux_ecs" }

[target.'cfg(target_os = "macos")'.dependencies]
vmux_gamma = { path = "../vmux_gamma" }
vmux_epsilon = { path = "../vmux_epsilon", optional = true }

[dev-dependencies]
vmux_zeta = { path = "../vmux_zeta" }

[target.'cfg(unix)'.dev-dependencies]
vmux_eta = { path = "../vmux_eta" }
"#
        .to_string(),
    )]);
    for peer in [
        "vmux_beta",
        "vmux_gamma",
        "vmux_delta",
        "vmux_epsilon",
        "vmux_zeta",
        "vmux_eta",
    ] {
        manifests.insert(peer.to_string(), format!("[package]\nname = \"{peer}\"\n"));
    }

    let expected = parse_feature_sibling_baseline(
        "vmux_alpha|vmux_beta|required\n\
         vmux_alpha|vmux_delta|optional\n\
         vmux_alpha|vmux_epsilon|optional\n\
         vmux_alpha|vmux_gamma|required\n",
    )
    .expect("valid expected edges");
    assert_eq!(extract_feature_sibling_deps(&manifests), expected);
}

#[test]
fn feature_sibling_deps_ratchet_enforces_monotonic_shrink_and_downgrades() {
    let baseline = parse_feature_sibling_baseline(
        "vmux_a|vmux_b|required\n\
         vmux_a|vmux_c|optional\n\
         vmux_b|vmux_c|optional\n",
    )
    .expect("valid baseline");

    assert!(evaluate_feature_sibling_ratchet(&baseline, &baseline).is_empty());

    let regressed = parse_feature_sibling_baseline(
        "vmux_a|vmux_b|required\n\
         vmux_a|vmux_c|required\n\
         vmux_b|vmux_c|optional\n\
         vmux_c|vmux_d|optional\n",
    )
    .expect("valid regressed edges");
    let regressed_violations = evaluate_feature_sibling_ratchet(&regressed, &baseline);
    assert_eq!(regressed_violations.len(), 2);
    assert!(
        regressed_violations
            .iter()
            .any(|v| v.contains("vmux_a -> vmux_c") && v.contains("upgraded"))
    );
    assert!(
        regressed_violations
            .iter()
            .any(|v| v.contains("vmux_c -> vmux_d") && v.contains("new sibling"))
    );

    let shrunk = parse_feature_sibling_baseline(
        "vmux_a|vmux_b|optional\n\
         vmux_a|vmux_c|optional\n",
    )
    .expect("valid shrunk edges");
    let stale_violations = evaluate_feature_sibling_ratchet(&shrunk, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("vmux_a -> vmux_b") && v.contains("stale"))
    );
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("vmux_b -> vmux_c") && v.contains("stale"))
    );

    assert!(evaluate_feature_sibling_ratchet(&shrunk, &shrunk).is_empty());
    assert!(evaluate_feature_sibling_baseline_growth(&shrunk, &baseline).is_empty());

    let growth_violations = evaluate_feature_sibling_baseline_growth(&regressed, &baseline);
    assert_eq!(growth_violations.len(), 2);
    assert!(
        growth_violations
            .iter()
            .any(|v| v.contains("vmux_a|vmux_c") && v.contains("upgraded"))
    );
    assert!(
        growth_violations
            .iter()
            .any(|v| v.contains("vmux_c|vmux_d") && v.contains("new baseline entry"))
    );

    assert!(
        parse_feature_sibling_baseline("vmux_b|vmux_c|optional\nvmux_a|vmux_c|optional\n").is_err()
    );
    assert!(
        parse_feature_sibling_baseline("vmux_a|vmux_b|optional\nvmux_a|vmux_b|required\n").is_err()
    );
    assert!(parse_feature_sibling_baseline("vmux_a|vmux_a|optional\n").is_err());
    assert!(parse_feature_sibling_baseline("vmux_a|vmux_b|dev\n").is_err());
    assert!(parse_feature_sibling_baseline("vmux_a|vmux_b\n").is_err());
}

fn collect_feature_sibling_deps(root: &Path) -> BTreeMap<(String, String), FeatureSiblingDepKind> {
    let feature_root = root.join("crates/product/feature");
    let entries = std::fs::read_dir(&feature_root).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", feature_root.display());
    });
    let mut manifests = BTreeMap::new();
    for entry in entries.flatten() {
        let manifest_path = entry.path().join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let source = std::fs::read_to_string(&manifest_path).unwrap_or_else(|error| {
            panic!("failed to read {}: {error}", manifest_path.display());
        });
        let table: toml::Table = toml::from_str(&source).unwrap_or_else(|error| {
            panic!("failed to parse {}: {error}", manifest_path.display());
        });
        let crate_name = table
            .get("package")
            .and_then(toml::Value::as_table)
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("missing package.name in {}", manifest_path.display()));
        manifests.insert(crate_name.to_string(), source);
    }
    extract_feature_sibling_deps(&manifests)
}

fn extract_feature_sibling_deps(
    manifests: &BTreeMap<String, String>,
) -> BTreeMap<(String, String), FeatureSiblingDepKind> {
    let feature_crates: BTreeSet<&str> = manifests.keys().map(String::as_str).collect();
    let mut edges: BTreeMap<(String, String), FeatureSiblingDepKind> = BTreeMap::new();
    for (source_crate, manifest_source) in manifests {
        let table: toml::Table = toml::from_str(manifest_source).unwrap_or_else(|error| {
            panic!("failed to parse Cargo.toml for `{source_crate}`: {error}");
        });
        if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
            record_sibling_dep_section(source_crate, section, &feature_crates, &mut edges);
        }
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            for target_table in targets.values().filter_map(toml::Value::as_table) {
                if let Some(section) = target_table
                    .get("dependencies")
                    .and_then(toml::Value::as_table)
                {
                    record_sibling_dep_section(source_crate, section, &feature_crates, &mut edges);
                }
            }
        }
    }
    edges
}

fn record_sibling_dep_section(
    source_crate: &str,
    section: &toml::Table,
    feature_crates: &BTreeSet<&str>,
    edges: &mut BTreeMap<(String, String), FeatureSiblingDepKind>,
) {
    for (key, value) in section {
        let (target_crate, kind) = match value.as_table() {
            Some(dep_table) => {
                let target = dep_table
                    .get("package")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(key.as_str());
                let optional = dep_table
                    .get("optional")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false);
                let kind = if optional {
                    FeatureSiblingDepKind::Optional
                } else {
                    FeatureSiblingDepKind::Required
                };
                (target, kind)
            }
            None => (key.as_str(), FeatureSiblingDepKind::Required),
        };
        if target_crate == source_crate || !feature_crates.contains(target_crate) {
            continue;
        }
        let edge_key = (source_crate.to_string(), target_crate.to_string());
        edges
            .entry(edge_key)
            .and_modify(|existing| *existing = existing.merge(kind))
            .or_insert(kind);
    }
}

fn evaluate_feature_sibling_ratchet(
    current: &BTreeMap<(String, String), FeatureSiblingDepKind>,
    baseline: &BTreeMap<(String, String), FeatureSiblingDepKind>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for ((source, target), &actual) in current {
        match baseline.get(&(source.clone(), target.clone())).copied() {
            None => violations.push(format!(
                "{source} -> {target} ({}): new sibling feature dependency is forbidden",
                actual.as_str()
            )),
            Some(FeatureSiblingDepKind::Optional) if actual == FeatureSiblingDepKind::Required => {
                violations.push(format!(
                    "{source} -> {target}: sibling feature dependency upgraded from optional to required"
                ));
            }
            Some(FeatureSiblingDepKind::Required) if actual == FeatureSiblingDepKind::Optional => {
                violations.push(format!(
                    "{source} -> {target}: stale baseline kind (baseline allows required, manifest is optional); ratchet down to optional in {FEATURE_SIBLING_BASELINE_REL_PATH}"
                ));
            }
            Some(_) => {}
        }
    }
    for ((source, target), &allowed) in baseline {
        if !current.contains_key(&(source.clone(), target.clone())) {
            violations.push(format!(
                "{source} -> {target} ({}): stale baseline entry (edge removed); remove from {FEATURE_SIBLING_BASELINE_REL_PATH}",
                allowed.as_str()
            ));
        }
    }
    violations
}

fn evaluate_feature_sibling_baseline_growth(
    current: &BTreeMap<(String, String), FeatureSiblingDepKind>,
    base: &BTreeMap<(String, String), FeatureSiblingDepKind>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for ((source, target), &kind) in current {
        match base.get(&(source.clone(), target.clone())).copied() {
            None => violations.push(format!(
                "{source}|{target}|{}: new baseline entry",
                kind.as_str()
            )),
            Some(FeatureSiblingDepKind::Optional) if kind == FeatureSiblingDepKind::Required => {
                violations.push(format!(
                    "{source}|{target}: baseline entry upgraded from optional to required"
                ));
            }
            Some(_) => {}
        }
    }
    violations
}

fn parse_feature_sibling_baseline(
    content: &str,
) -> Result<BTreeMap<(String, String), FeatureSiblingDepKind>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<(String, String)> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<source_crate>|<target_crate>|<required|optional>`)",
                index + 1
            ));
        }
        if parts[0] == parts[1] {
            return Err(format!(
                "line {}: self-dependency `{}` is invalid in `{line}`",
                index + 1,
                parts[0]
            ));
        }
        let kind = match parts[2] {
            "required" => FeatureSiblingDepKind::Required,
            "optional" => FeatureSiblingDepKind::Optional,
            other => {
                return Err(format!(
                    "line {}: invalid dependency kind `{other}` in `{line}` (expected `required` or `optional`)",
                    index + 1
                ));
            }
        };
        let key = (parts[0].to_string(), parts[1].to_string());
        if let Some(prev) = &previous
            && key <= *prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{}|{}` after `{}|{}`)",
                index + 1,
                key.0,
                key.1,
                prev.0,
                prev.1
            ));
        }
        previous = Some(key.clone());
        entries.insert(key, kind);
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
}

fn resolve_base_ref(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"))
}
