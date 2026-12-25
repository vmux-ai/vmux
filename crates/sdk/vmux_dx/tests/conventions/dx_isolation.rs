use std::path::Path;
use std::process::Command;

use quote::ToTokens;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, LitStr};

use super::Workspace;

const FORBIDDEN_DX_LITERALS: &[&str] = &[
    "vmux://",
    "website/public/",
    "vmux_desktop",
    "vmux_mobile",
    "vmux_browser",
    "bevy_cef",
    "vmux_cef",
    "vmux_vm",
];

const HEAVY_OPTIONAL_DX_DEPS: &[&str] = &[
    "base64",
    "bevy_app",
    "bevy_ecs",
    "bevy_tasks",
    "filetime",
    "flate2",
    "globset",
    "libc",
    "minisign-verify",
    "plist",
    "semver",
    "tar",
    "vmux_ci",
    "vmux_demo",
    "vmux_ecs",
    "vmux_job",
    "vmux_package",
    "vmux_tui_dom",
    "yaml-rust2",
];

#[test]
fn dx_production_sources_do_not_hardcode_product_routes_or_website_paths() {
    let root = Workspace::current().0;
    let dx_src = root.join("crates/sdk/vmux_dx/src");
    let mut violations = Vec::new();
    walk_dx_production_sources(&dx_src, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let found = collect_forbidden_literals(&file);
        if found.is_empty() {
            return;
        }
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let base_count = load_base_forbidden_count(&root, &rel);
        if let Some(error) = evaluate_dx_literals(&rel, &found, base_count) {
            violations.push(error);
        }
    });

    assert!(
        violations.is_empty(),
        "vmux_dx production sources must stay decoupled from product vmux:// routes and website/public/ asset paths (move product catalogs to RON/data files):\n{}",
        violations.join("\n")
    );
}

#[test]
fn dx_isolation_rejects_new_product_routes_and_website_paths_while_allowing_tests() {
    let bad = syn::parse_file(
        r#"
        fn route() -> &'static str { "vmux://sessions/" }
        fn output() -> &'static str { "website/public/vmux-demo.jpg" }
        #[cfg(test)]
        mod tests {
            fn fixture() -> &'static str { "vmux://sessions/" }
        }
        "#,
    )
    .unwrap();
    let found = collect_forbidden_literals(&bad);
    assert_eq!(found.len(), 2);
    assert!(evaluate_dx_literals("crates/sdk/vmux_dx/src/foo.rs", &found, 0).is_some());
    assert!(evaluate_dx_literals("crates/sdk/vmux_dx/src/foo.rs", &found, 2).is_none());
    assert!(evaluate_dx_literals("crates/sdk/vmux_dx/src/foo.rs", &found, 1).is_some());

    let clean = syn::parse_file(
        r#"
        const CATALOG: &str = "website/screenshots.ron";
        "#,
    )
    .unwrap();
    assert!(collect_forbidden_literals(&clean).is_empty());
}

#[test]
fn dx_bootstrap_features_do_not_depend_on_vmux_demo() {
    let root = Workspace::current().0;
    let dx_manifest =
        std::fs::read_to_string(root.join("crates/sdk/vmux_dx/Cargo.toml")).expect("read vmux_dx");
    let cli_manifest = std::fs::read_to_string(root.join("crates/product/app/vmux_cli/Cargo.toml"))
        .expect("read vmux_cli");
    let project_config = std::fs::read_to_string(root.join("vmux.toml")).expect("read vmux.toml");

    let mut violations = audit_demo_isolation(&dx_manifest, &cli_manifest, &project_config);
    for forbidden_path in [
        "crates/sdk/vmux_dx/src/demo",
        "crates/sdk/vmux_dx/src/driver/demo",
        "crates/sdk/vmux_dx/src/driver/demo.rs",
        "crates/sdk/vmux_dx/src/screenshot",
        "crates/sdk/vmux_dx/src/screenshot.rs",
        "crates/sdk/vmux_dx/src/driver/screenshot",
        "crates/sdk/vmux_dx/src/driver/screenshot.rs",
    ] {
        if root.join(forbidden_path).exists() {
            violations.push(format!(
                "{forbidden_path} must remain extracted in crates/sdk/vmux_demo"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "demo recording and screenshot tooling must stay isolated from the default dx bootstrap:\n{}",
        violations.join("\n")
    );
}

#[test]
fn demo_isolation_guard_rejects_demo_in_bootstrap_features_and_accepts_optional_wiring() {
    let clean_dx = r#"
[features]
default = ["development"]
development = ["ci-runtime"]
demo = ["development", "dep:vmux_demo"]
ci-syntax = ["dep:syn"]

[dependencies]
vmux_demo = { path = "../vmux_demo", optional = true }
"#;
    let clean_cli = r#"
[features]
default = ["runtime", "dx"]
dx = ["dep:vmux_dx"]
demo = ["dx", "vmux_dx/demo"]
ci-syntax = ["dx", "vmux_dx/ci-syntax"]
"#;
    let clean_vmux = r#"
[targets.cli]
bootstrap_features = "dx,ci-syntax"
[workspace]
bootstrap_crates = ["crates/sdk/vmux_dx", "crates/product/app/vmux_cli"]
"#;
    assert!(audit_demo_isolation(clean_dx, clean_cli, clean_vmux).is_empty());

    let bad_dx = r#"
[features]
default = ["development", "demo"]
development = ["dep:vmux_demo"]
[dependencies]
vmux_demo = { path = "../vmux_demo" }
"#;
    let bad_cli = r#"
[features]
dx = ["dep:vmux_dx", "vmux_dx/demo"]
ci-syntax = ["dx", "demo"]
"#;
    let bad_vmux = r#"
[targets.cli]
bootstrap_features = "dx,ci-syntax,demo"
[workspace]
bootstrap_crates = ["crates/sdk/vmux_dx", "crates/sdk/vmux_demo"]
"#;
    let violations = audit_demo_isolation(bad_dx, bad_cli, bad_vmux);
    assert!(
        violations.len() >= 6,
        "expected violations for every leaky edge, got: {violations:?}"
    );
}

#[test]
fn dx_stays_decoupled_from_extracted_vmux_package_workflows() {
    let root = Workspace::current().0;
    let dx_manifest =
        std::fs::read_to_string(root.join("crates/sdk/vmux_dx/Cargo.toml")).expect("read vmux_dx");
    let mut violations = Vec::new();
    for forbidden_path in [
        "crates/sdk/vmux_dx/src/package",
        "crates/sdk/vmux_dx/src/package.rs",
        "crates/sdk/vmux_dx/src/cli_package",
        "crates/sdk/vmux_dx/src/cli_package.rs",
        "crates/sdk/vmux_dx/src/publication",
        "crates/sdk/vmux_dx/src/publication.rs",
        "crates/sdk/vmux_dx/src/updates",
        "crates/sdk/vmux_dx/src/updates.rs",
        "crates/sdk/vmux_dx/src/version_bump.rs",
        "crates/sdk/vmux_dx/src/bundle.rs",
        "crates/sdk/vmux_dx/src/native/bundle.rs",
    ] {
        if root.join(forbidden_path).exists() {
            violations.push(format!(
                "{forbidden_path} must remain extracted in crates/sdk/vmux_package"
            ));
        }
    }
    if let Ok(dx) = toml::from_str::<toml::Table>(&dx_manifest)
        && let Some(deps) = dx.get("dependencies").and_then(toml::Value::as_table)
    {
        for dep in ["base64", "flate2", "minisign-verify", "tar", "vmux_package"] {
            if deps.contains_key(dep) {
                violations.push(format!(
                    "crates/sdk/vmux_dx/Cargo.toml must not depend on `{dep}`; packaging/update/archive deps live in crates/sdk/vmux_package"
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "packaging, publication, update, version-bump, and bundle workflows must stay extracted in crates/sdk/vmux_package:\n{}",
        violations.join("\n")
    );
}

#[test]
fn dx_stays_decoupled_from_extracted_vmux_ci_workflows() {
    let root = Workspace::current().0;
    let dx_manifest =
        std::fs::read_to_string(root.join("crates/sdk/vmux_dx/Cargo.toml")).expect("read vmux_dx");
    let mut violations = Vec::new();
    for forbidden_path in [
        "crates/sdk/vmux_dx/src/ci",
        "crates/sdk/vmux_dx/src/ci.rs",
        "crates/sdk/vmux_dx/src/ci_main.rs",
        "crates/sdk/vmux_dx/src/ci_scope",
        "crates/sdk/vmux_dx/src/ci_scope.rs",
        "crates/sdk/vmux_dx/src/ci_changes",
        "crates/sdk/vmux_dx/src/ci_changes.rs",
        "crates/sdk/vmux_dx/src/architecture",
        "crates/sdk/vmux_dx/src/architecture.rs",
        "crates/sdk/vmux_dx/src/check",
        "crates/sdk/vmux_dx/src/check.rs",
        "crates/sdk/vmux_dx/src/compiler_lint",
        "crates/sdk/vmux_dx/src/compiler_lint.rs",
        "crates/sdk/vmux_dx/tests/architecture.rs",
    ] {
        if root.join(forbidden_path).exists() {
            violations.push(format!(
                "{forbidden_path} must remain extracted in crates/sdk/vmux_ci"
            ));
        }
    }
    if let Ok(dx) = toml::from_str::<toml::Table>(&dx_manifest) {
        if let Some(deps) = dx.get("dependencies").and_then(toml::Value::as_table) {
            for dep in [
                "filetime",
                "globset",
                "proc-macro2",
                "semver",
                "syn",
                "vmux_ci",
            ] {
                if deps.contains_key(dep) {
                    violations.push(format!(
                        "crates/sdk/vmux_dx/Cargo.toml must not depend on `{dep}`; CI/architecture/syntax deps live in crates/sdk/vmux_ci"
                    ));
                }
            }
        }
        if let Some(features) = dx.get("features").and_then(toml::Value::as_table)
            && features.contains_key("ci-syntax")
        {
            violations.push(
                "crates/sdk/vmux_dx/Cargo.toml must not declare `ci-syntax`; syntax analysis lives in crates/sdk/vmux_ci"
                    .into(),
            );
        }
    }
    assert!(
        violations.is_empty(),
        "CI runtime, scoping, architecture audit, check, and compiler-lint workflows must stay extracted in crates/sdk/vmux_ci:\n{}",
        violations.join("\n")
    );
}

#[test]
fn dx_no_default_features_stays_decoupled_from_runtime_and_release_dependencies() {
    let root = Workspace::current().0;
    let dx_manifest =
        std::fs::read_to_string(root.join("crates/sdk/vmux_dx/Cargo.toml")).expect("read vmux_dx");
    let violations = audit_no_default_features_decoupling(&dx_manifest);
    assert!(
        violations.is_empty(),
        "vmux_dx --no-default-features must stay lightweight for conventions/policy without Bevy/ECS/TUI/release/packaging dependencies (VMX-1010):\n{}",
        violations.join("\n")
    );
}

#[test]
fn no_default_features_decoupling_guard_rejects_unconditional_heavy_deps() {
    let clean = r#"
[dependencies]
vmux_feature = { path = "../vmux_feature", default-features = false, features = ["manifest"] }
bevy_ecs = { workspace = true, optional = true }
plist = { version = "1", optional = true }
"#;
    assert!(audit_no_default_features_decoupling(clean).is_empty());

    let bad = r#"
[dependencies]
vmux_feature = { path = "../vmux_feature", default-features = false, features = ["ecs"] }
bevy_ecs = { workspace = true }
plist = "1"
"#;
    let violations = audit_no_default_features_decoupling(bad);
    assert_eq!(violations.len(), 3, "got: {violations:?}");
}

fn audit_no_default_features_decoupling(dx_toml: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let Ok(dx) = toml::from_str::<toml::Table>(dx_toml) else {
        return violations;
    };
    let Some(deps) = dx.get("dependencies").and_then(toml::Value::as_table) else {
        return violations;
    };
    for dep_name in HEAVY_OPTIONAL_DX_DEPS {
        if let Some(spec) = deps.get(*dep_name) {
            let is_optional = spec
                .as_table()
                .and_then(|table| table.get("optional"))
                .and_then(toml::Value::as_bool)
                == Some(true);
            if !is_optional {
                violations.push(format!(
                    "crates/sdk/vmux_dx/Cargo.toml: `{dep_name}` must be optional = true so --no-default-features stays lightweight"
                ));
            }
        }
    }
    if let Some(feature_dep) = deps.get("vmux_feature").and_then(toml::Value::as_table) {
        let default_features = feature_dep
            .get("default-features")
            .and_then(toml::Value::as_bool)
            .unwrap_or(true);
        let enables_ecs = feature_dep
            .get("features")
            .and_then(toml::Value::as_array)
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("ecs")));
        if default_features || enables_ecs {
            violations.push(
                "crates/sdk/vmux_dx/Cargo.toml: `vmux_feature` must use default-features = false without unconditional `ecs` feature".into(),
            );
        }
    }
    violations
}

fn audit_demo_isolation(dx_toml: &str, cli_toml: &str, vmux_toml: &str) -> Vec<String> {
    let mut violations = Vec::new();
    if let Ok(dx) = toml::from_str::<toml::Table>(dx_toml) {
        if let Some(dep) = dx
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .and_then(|deps| deps.get("vmux_demo"))
            && dep
                .as_table()
                .and_then(|spec| spec.get("optional"))
                .and_then(toml::Value::as_bool)
                != Some(true)
        {
            violations.push(
                "crates/sdk/vmux_dx/Cargo.toml: vmux_demo dependency must be optional".into(),
            );
        }
        if let Some(features) = dx.get("features").and_then(toml::Value::as_table) {
            for name in ["default", "development", "ci-runtime", "ci-syntax"] {
                if feature_mentions_demo(features, name) {
                    violations.push(format!(
                        "crates/sdk/vmux_dx/Cargo.toml: feature `{name}` must not enable demo or vmux_demo"
                    ));
                }
            }
        }
    }
    if let Ok(cli) = toml::from_str::<toml::Table>(cli_toml)
        && let Some(features) = cli.get("features").and_then(toml::Value::as_table)
    {
        for name in ["default", "dx", "ci-syntax", "runtime"] {
            if feature_mentions_demo(features, name) {
                violations.push(format!(
                    "crates/product/app/vmux_cli/Cargo.toml: feature `{name}` must not enable demo or vmux_demo"
                ));
            }
        }
    }
    if let Ok(vmux) = toml::from_str::<toml::Table>(vmux_toml) {
        if let Some(features) = vmux
            .get("targets")
            .and_then(toml::Value::as_table)
            .and_then(|targets| targets.get("cli"))
            .and_then(toml::Value::as_table)
            .and_then(|cli| cli.get("bootstrap_features"))
            .and_then(toml::Value::as_str)
            && features
                .split(',')
                .any(|item| matches!(item.trim(), "demo" | "vmux_demo"))
        {
            violations
                .push("vmux.toml: [targets.cli].bootstrap_features must not include demo".into());
        }
        if let Some(crates) = vmux
            .get("workspace")
            .and_then(toml::Value::as_table)
            .and_then(|ws| ws.get("bootstrap_crates"))
            .and_then(toml::Value::as_array)
            && crates.iter().any(|entry| {
                entry
                    .as_str()
                    .is_some_and(|path| path.contains("vmux_demo"))
            })
        {
            violations.push(
                "vmux.toml: [workspace].bootstrap_crates must not include crates/sdk/vmux_demo"
                    .into(),
            );
        }
    }
    violations
}

fn feature_mentions_demo(features: &toml::Table, name: &str) -> bool {
    features
        .get(name)
        .and_then(toml::Value::as_array)
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry.as_str().is_some_and(|value| {
                    value == "demo"
                        || value == "dep:vmux_demo"
                        || value.starts_with("vmux_demo/")
                        || value.ends_with("/demo")
                })
            })
        })
}

fn evaluate_dx_literals(rel: &str, found: &[String], base_count: usize) -> Option<String> {
    if found.len() <= base_count {
        return None;
    }
    Some(format!(
        "{rel}: contains {} product/website literal(s) (baseline {base_count}): {}",
        found.len(),
        found.join(", ")
    ))
}

fn load_base_forbidden_count(root: &Path, rel: &str) -> usize {
    let output = Command::new("git")
        .args(["show", &format!("origin/main:{rel}")])
        .current_dir(root)
        .output()
        .ok();
    let Some(output) = output.filter(|out| out.status.success()) else {
        return 0;
    };
    let Ok(source) = String::from_utf8(output.stdout) else {
        return 0;
    };
    let Ok(file) = syn::parse_file(&source) else {
        return 0;
    };
    collect_forbidden_literals(&file).len()
}

fn collect_forbidden_literals(file: &syn::File) -> Vec<String> {
    let mut collector = ForbiddenLiteralCollector::default();
    for item in &file.items {
        if !is_cfg_test_item(item) {
            collector.visit_item(item);
        }
    }
    collector.found
}

#[derive(Default)]
struct ForbiddenLiteralCollector {
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for ForbiddenLiteralCollector {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_lit_str(&mut self, literal: &'ast LitStr) {
        let value = literal.value();
        if FORBIDDEN_DX_LITERALS
            .iter()
            .any(|needle| value.contains(needle))
        {
            self.found.push(format!("{value:?}"));
        }
    }
}

fn is_cfg_test_item(item: &Item) -> bool {
    let attrs: &[Attribute] = match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => return false,
    };
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .to_token_stream()
                .to_string()
                .replace(' ', "")
                .contains("(test)")
    })
}

fn walk_dx_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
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
            if matches!(name, "target" | "tests" | "benches" | "examples" | "lints") {
                continue;
            }
            walk_dx_production_sources(&path, root, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs")
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = std::fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
