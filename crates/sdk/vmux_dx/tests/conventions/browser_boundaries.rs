use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{ExprCall, ExprMethodCall, ExprPath, ImplItemFn, ItemFn, ItemMod, TraitItemFn};

use super::{Workspace, cfg_test, test_source, walk};

const ALLOWED_BROWSER_PRODUCT_DEPS: &[&str] = &[
    "vmux_command",
    "vmux_input",
    "vmux_layout",
    "vmux_session",
    "vmux_setting",
    "vmux_tool",
];

#[test]
fn vmux_browser_only_depends_on_allowlisted_sibling_product_crates() {
    let root = Workspace::current().0;
    let product_crates = collect_sibling_product_crates(&root.join("crates/product"));
    let manifest_path = root.join("crates/product/vmux_browser/Cargo.toml");
    let manifest_source =
        std::fs::read_to_string(&manifest_path).expect("read vmux_browser/Cargo.toml");
    let direct_deps = manifest_dependencies(&manifest_source);
    let actual: BTreeSet<String> = direct_deps.intersection(&product_crates).cloned().collect();
    let allowed: BTreeSet<String> = ALLOWED_BROWSER_PRODUCT_DEPS
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let report = evaluate_browser_product_deps(&actual, &allowed);
    assert!(report.is_ok(), "{}", report.unwrap_err());
}

#[test]
fn vmux_browser_avoids_static_schedule_helpers_and_sync_settings_reads() {
    let root = Workspace::current().0;
    let src_dir = root.join("crates/product/vmux_browser/src");
    let mut violations = Vec::new();
    walk(&src_dir, &mut |path, source| {
        if test_source(path) {
            return;
        }
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        violations.extend(audit_browser_source(&rel, source));
    });
    assert!(
        violations.is_empty(),
        "vmux_browser must compose schedules via Bevy Plugins and read settings from ECS resources:\n{}",
        violations.join("\n")
    );
}

#[test]
fn browser_dependency_guard_rejects_new_deps_and_stale_allowlist_entries() {
    let allowed: BTreeSet<String> = ["vmux_command", "vmux_layout"]
        .into_iter()
        .map(str::to_string)
        .collect();

    let clean: BTreeSet<String> = ["vmux_command", "vmux_layout"]
        .into_iter()
        .map(str::to_string)
        .collect();
    assert!(evaluate_browser_product_deps(&clean, &allowed).is_ok());

    let regressed: BTreeSet<String> = ["vmux_command", "vmux_layout", "vmux_space"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let err = evaluate_browser_product_deps(&regressed, &allowed).unwrap_err();
    assert!(err.contains("vmux_space"), "{err}");

    let shrunk: BTreeSet<String> = ["vmux_layout"].into_iter().map(str::to_string).collect();
    let stale = evaluate_browser_product_deps(&shrunk, &allowed).unwrap_err();
    assert!(stale.contains("vmux_command"), "{stale}");
}

#[test]
fn browser_manifest_parser_detects_direct_target_dev_and_renamed_deps() {
    let manifest = r#"
[package]
name = "vmux_browser"

[dependencies]
vmux_command = { path = "../feature/vmux_command" }
space_alias = { package = "vmux_space", path = "../feature/vmux_space" }

[target.'cfg(target_os = "macos")'.dependencies]
vmux_input = { path = "../feature/vmux_input" }

[dev-dependencies]
vmux_history = { path = "../feature/vmux_history" }
"#;
    assert_eq!(
        manifest_dependencies(manifest),
        BTreeSet::from([
            "vmux_command".to_string(),
            "vmux_history".to_string(),
            "vmux_input".to_string(),
            "vmux_space".to_string(),
        ])
    );
}

#[test]
fn browser_source_guard_rejects_configure_schedule_and_from_disk() {
    let bad_schedule = r#"
pub struct BrowserPlugin;
impl BrowserPlugin {
    pub fn configure_schedule(app: &mut App) -> &mut App {
        app
    }
}
"#;
    let schedule_violations = audit_browser_source("src/lib.rs", bad_schedule);
    assert!(
        schedule_violations
            .iter()
            .any(|v| v.contains("configure_schedule")),
        "{schedule_violations:?}"
    );

    let bad_disk = r#"
impl Plugin for BrowserPlugin {
    fn build(&self, app: &mut App) {
        let _ = vmux_setting::AppearanceSettings::from_disk();
    }
}
"#;
    let disk_violations = audit_browser_source("src/lib.rs", bad_disk);
    assert!(
        disk_violations.iter().any(|v| v.contains("from_disk")),
        "{disk_violations:?}"
    );

    let good = r#"
pub struct BrowserSchedulePlugin;
impl Plugin for BrowserSchedulePlugin {
    fn build(&self, app: &mut App) {
        let _ = app.world().get_resource::<AppearanceSettings>();
    }
}
#[cfg(test)]
mod tests {
    fn configure_schedule() {}
    fn reads() { let _ = AppearanceSettings::from_disk(); }
}
"#;
    assert!(audit_browser_source("src/lib.rs", good).is_empty());
}

fn evaluate_browser_product_deps(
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
            "unexpected sibling product dependencies in vmux_browser/Cargo.toml (depend on vmux_ecs/vmux_api contracts instead): {:?}",
            unexpected
        ));
    }
    if !stale.is_empty() {
        lines.push(format!(
            "stale entries in ALLOWED_BROWSER_PRODUCT_DEPS (ratchet down the allowlist by removing): {:?}",
            stale
        ));
    }
    Err(lines.join("\n"))
}

fn collect_sibling_product_crates(dir: &Path) -> BTreeSet<String> {
    let mut crates = BTreeSet::new();
    visit_product_manifests(dir, &mut crates);
    crates.remove("vmux_browser");
    crates
}

fn visit_product_manifests(dir: &Path, crates: &mut BTreeSet<String>) {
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
            visit_product_manifests(&path, crates);
            continue;
        }
        if name != "Cargo.toml" {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = toml::from_str::<toml::Value>(&content) else {
            continue;
        };
        if let Some(pkg) = value
            .get("package")
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
        {
            crates.insert(pkg.to_string());
        }
    }
}

fn manifest_dependencies(content: &str) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    let Ok(value) = toml::from_str::<toml::Value>(content) else {
        return deps;
    };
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

fn collect_dep_names(table: &toml::map::Map<String, toml::Value>, deps: &mut BTreeSet<String>) {
    for (key, spec) in table {
        let package = spec
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(key.as_str());
        deps.insert(package.to_string());
    }
}

struct BrowserSourceAudit<'a> {
    rel: &'a str,
    violations: Vec<String>,
}

impl<'ast> Visit<'ast> for BrowserSourceAudit<'_> {
    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if cfg_test(&module.attrs) {
            return;
        }
        visit::visit_item_mod(self, module);
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        if cfg_test(&func.attrs) {
            return;
        }
        let name = func.sig.ident.to_string();
        if matches!(name.as_str(), "configure_schedule" | "configure_schedules") {
            self.violations.push(format!(
                "{}: static schedule helper `{name}` is forbidden; compose via a Bevy Plugin",
                self.rel
            ));
        }
        visit::visit_item_fn(self, func);
    }

    fn visit_impl_item_fn(&mut self, func: &'ast ImplItemFn) {
        if cfg_test(&func.attrs) {
            return;
        }
        let name = func.sig.ident.to_string();
        if matches!(name.as_str(), "configure_schedule" | "configure_schedules") {
            self.violations.push(format!(
                "{}: static schedule helper `{name}` is forbidden; compose via a Bevy Plugin",
                self.rel
            ));
        }
        visit::visit_impl_item_fn(self, func);
    }

    fn visit_trait_item_fn(&mut self, func: &'ast TraitItemFn) {
        if cfg_test(&func.attrs) {
            return;
        }
        let name = func.sig.ident.to_string();
        if matches!(name.as_str(), "configure_schedule" | "configure_schedules") {
            self.violations.push(format!(
                "{}: static schedule helper `{name}` is forbidden; compose via a Bevy Plugin",
                self.rel
            ));
        }
        visit::visit_trait_item_fn(self, func);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let syn::Expr::Path(ExprPath { path, .. }) = call.func.as_ref()
            && path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "from_disk")
        {
            self.violations.push(format!(
                "{}: synchronous `from_disk` read is forbidden in vmux_browser; read ECS settings resources instead",
                self.rel
            ));
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == "from_disk" {
            self.violations.push(format!(
                "{}: synchronous `from_disk` read is forbidden in vmux_browser; read ECS settings resources instead",
                self.rel
            ));
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn audit_browser_source(rel: &str, source: &str) -> Vec<String> {
    let Ok(file) = syn::parse_file(source) else {
        return vec![format!("{rel}: failed to parse Rust source")];
    };
    let mut audit = BrowserSourceAudit {
        rel,
        violations: Vec::new(),
    };
    audit.visit_file(&file);
    audit.violations
}
