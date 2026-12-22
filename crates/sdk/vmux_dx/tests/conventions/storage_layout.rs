use std::path::{Path, PathBuf};
use std::process::Command;

use quote::ToTokens;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprMethodCall, Item, Lit, LitStr};
use vmux_feature::manifest::FeatureManifest;

use super::Workspace;

#[test]
fn manifest_files_use_vmux_ron_exclusively() {
    let root = Workspace::current().0;
    let output = Command::new("git")
        .args(["ls-files", "*feature.ron", "*vmux.ron"])
        .current_dir(&root)
        .output()
        .expect("git ls-files manifest inventory");
    assert!(
        output.status.success(),
        "git ls-files failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut legacy_feature_rons = Vec::new();
    let mut vmux_rons = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = Path::new(trimmed);
        match path.file_name().and_then(|name| name.to_str()) {
            Some("feature.ron") => legacy_feature_rons.push(trimmed.to_string()),
            Some("vmux.ron") => vmux_rons.push(PathBuf::from(trimmed)),
            _ => {}
        }
    }
    assert!(
        legacy_feature_rons.is_empty(),
        "tracked feature.ron files are forbidden; rename to vmux.ron:\n{}",
        legacy_feature_rons.join("\n")
    );
    assert!(
        vmux_rons.len() >= 30,
        "expected >= 30 tracked vmux.ron manifests, found {}",
        vmux_rons.len()
    );
    let mut parse_errors = Vec::new();
    for relative in &vmux_rons {
        let full = root.join(relative);
        let source = std::fs::read_to_string(&full)
            .unwrap_or_else(|error| panic!("read {}: {error}", relative.display()));
        if let Err(error) = FeatureManifest::try_parse(&source) {
            parse_errors.push(format!("{}: {error}", relative.display()));
        }
    }
    assert!(
        parse_errors.is_empty(),
        "every tracked vmux.ron manifest must parse cleanly:\n{}",
        parse_errors.join("\n")
    );
}

const ALLOWED_EXTERNAL_OR_FRAMEWORK_TOML: &[&str] = &[
    "Cargo.toml",
    "Packager.toml",
    "clippy.toml",
    "config.toml",
    "deny.toml",
    "manifest.toml",
    "pyproject.toml",
    "rust-toolchain.toml",
    "rustfmt.toml",
    "tool-versions.toml",
    "vmux.toml",
    "wrangler.toml",
    "mise.toml",
    "taplo.toml",
    "stylua.toml",
    "typos.toml",
    "foundry.toml",
    "nextest.toml",
    "cliff.toml",
    "starship.toml",
    "alacritty.toml",
    "gleam.toml",
    "fly.toml",
    "hugo.toml",
    "netlify.toml",
    "vercel.toml",
    "pixi.toml",
    ".linear.toml",
];

const LEGACY_TOML_MIGRATION_OWNERS: &[(&str, &str)] = &[
    ("crates/sdk/vmux_profile/src/storage.rs", "tools.toml"),
    ("crates/sdk/vmux_profile/src/storage.rs", "registry.toml"),
    ("crates/sdk/vmux_tool/src/storage/legacy.rs", "tools.toml"),
    (
        "crates/sdk/vmux_tool/src/storage/legacy.rs",
        "registry.toml",
    ),
    (
        "crates/product/feature/vmux_gallery/src/ui/icons.rs",
        "file.toml",
    ),
];

const RETIRED_JSON_FILES: &[&str] = &[
    "onboarding.json",
    "agent-models.json",
    "agent-modes.json",
    "agent-approvals.json",
    "tui.json",
    "pairing.json",
    "authorizations.json",
    "containers/settings.json",
];

const RETIRED_JSON_MIGRATION_OWNERS: &[(&str, &str)] = &[
    ("crates/sdk/vmux_profile/src/storage.rs", "onboarding.json"),
    (
        "crates/sdk/vmux_profile/src/storage.rs",
        "agent-models.json",
    ),
    ("crates/sdk/vmux_profile/src/storage.rs", "agent-modes.json"),
    (
        "crates/sdk/vmux_profile/src/storage.rs",
        "agent-approvals.json",
    ),
    ("crates/sdk/vmux_profile/src/storage.rs", "tui.json"),
    ("crates/sdk/vmux_profile/src/storage.rs", "settings.json"),
    ("crates/sdk/vmux_profile/src/remote_app.rs", "pairing.json"),
    (
        "crates/product/feature/vmux_session/src/preferences/file.rs",
        "agent-models.json",
    ),
    (
        "crates/product/feature/vmux_session/src/preferences/file.rs",
        "agent-modes.json",
    ),
    (
        "crates/product/feature/vmux_session/src/preferences/file.rs",
        "onboarding.json",
    ),
];

const ALLOWED_EXTERNAL_JSON_NAMES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "jsconfig.json",
    "manifest.json",
    "messages.json",
    "composer.json",
    "deno.json",
    "biome.json",
    ".claude.json",
    ".mcp.json",
    ".credentials.json",
    "auth.json",
    "settings.json",
    "meta.json",
    "config.json",
    "launch.json",
    "tasks.json",
    "extensions.json",
    "schema.json",
    "openapi.json",
];

#[test]
fn production_code_does_not_introduce_vmux_owned_toml_config_paths() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for literal in collect_disallowed_toml_literals(&rel, &file) {
            violations.push(format!(
                "{rel}: disallowed Vmux-owned TOML literal {literal}"
            ));
        }
    });

    assert!(
        violations.is_empty(),
        "Vmux-owned declarative configs must use canonical RON under vmux_profile::storage (never introduce new Vmux .toml files):\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_code_does_not_reintroduce_retired_json_state_files() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_production_sources(&crates_dir, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for literal in collect_retired_json_literals(&rel, &file) {
            violations.push(format!(
                "{rel}: retired Vmux JSON state literal {literal} (use canonical RON via vmux_profile::storage)"
            ));
        }
        if !rel.starts_with("crates/sdk/vmux_profile/src/") {
            let current = collect_adhoc_json_joins(&file);
            if !current.is_empty() {
                let baseline = load_base_adhoc_json_joins(&root, &rel);
                if current.len() > baseline {
                    violations.push(format!(
                        "{rel}: introduced new ad-hoc .join(\"*.json\") path ({} > baseline {baseline}): {} — register Vmux storage paths in vmux_profile::storage",
                        current.len(),
                        current.join(", ")
                    ));
                }
            }
        }
    });

    assert!(
        violations.is_empty(),
        "Vmux-owned state files must be registered in vmux_profile::storage and use canonical RON (never reintroduce retired or ad-hoc .json state files):\n{}",
        violations.join("\n")
    );
}

#[test]
fn vault_managed_path_consumes_profile_storage_ignore_lists() {
    let root = Workspace::current().0;
    let sync_path = root.join("crates/product/feature/vmux_vault/src/storage/sync.rs");
    let source = std::fs::read_to_string(&sync_path).expect("read vmux_vault storage/sync.rs");
    assert!(
        source.contains("VAULT_IGNORED_ROOTS"),
        "vmux_vault ManagedPath must consume vmux_profile::VAULT_IGNORED_ROOTS"
    );
    assert!(
        source.contains("VAULT_IGNORED_SUFFIXES"),
        "vmux_vault ManagedPath must consume vmux_profile::VAULT_IGNORED_SUFFIXES"
    );
    assert!(
        !source.contains("const IGNORED_ROOTS"),
        "vmux_vault ManagedPath must not duplicate IGNORED_ROOTS locally"
    );
}

#[test]
fn storage_layout_guards_reject_new_toml_and_retired_json_while_allowing_tests_and_external() {
    let bad_toml = syn::parse_file(
        r#"
        fn path(dir: &std::path::Path) -> std::path::PathBuf {
            dir.join("custom-feature.toml")
        }
        #[cfg(test)]
        mod tests {
            fn fixture() -> &'static str { "tools.toml" }
        }
        "#,
    )
    .unwrap();
    assert_eq!(
        collect_disallowed_toml_literals("crates/product/feature/vmux_foo/src/lib.rs", &bad_toml),
        vec!["\"custom-feature.toml\""]
    );

    let allowed_toml = syn::parse_file(
        r#"
        const MANIFEST: &str = "vmux.toml";
        const CODEX: &str = ".codex/config.toml";
        const EXT: &str = ".toml";
        "#,
    )
    .unwrap();
    assert!(
        collect_disallowed_toml_literals(
            "crates/product/feature/vmux_foo/src/lib.rs",
            &allowed_toml
        )
        .is_empty()
    );

    let bad_json = syn::parse_file(
        r#"
        fn legacy(dir: &std::path::Path) -> std::path::PathBuf {
            dir.join("onboarding.json")
        }
        fn adhoc(dir: &std::path::Path) -> std::path::PathBuf {
            dir.join("my-new-state.json")
        }
        "#,
    )
    .unwrap();
    assert_eq!(
        collect_retired_json_literals("crates/product/feature/vmux_foo/src/lib.rs", &bad_json),
        vec!["\"onboarding.json\""]
    );
    assert_eq!(
        collect_adhoc_json_joins(&bad_json),
        vec!["\"onboarding.json\"", "\"my-new-state.json\""]
    );
}

fn collect_disallowed_toml_literals(rel: &str, file: &syn::File) -> Vec<String> {
    let mut visitor = TomlLiteralVisitor {
        rel,
        found: Vec::new(),
    };
    for item in &file.items {
        if !is_cfg_test_item(item) {
            visitor.visit_item(item);
        }
    }
    visitor.found
}

struct TomlLiteralVisitor<'a> {
    rel: &'a str,
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for TomlLiteralVisitor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_lit_str(&mut self, literal: &'ast LitStr) {
        let value = literal.value();
        let trimmed = value.trim();
        if !trimmed.ends_with(".toml") || trimmed == ".toml" || trimmed.contains('\n') {
            return;
        }
        let token = trimmed.split_whitespace().last().unwrap_or(trimmed);
        let file_name = token.rsplit('/').next().unwrap_or(token);
        if file_name.is_empty() || file_name.starts_with('*') || file_name.contains('{') {
            return;
        }
        if ALLOWED_EXTERNAL_OR_FRAMEWORK_TOML.contains(&file_name) {
            return;
        }
        if LEGACY_TOML_MIGRATION_OWNERS
            .iter()
            .any(|(owner, name)| *owner == self.rel && *name == file_name)
        {
            return;
        }
        self.found.push(format!("{value:?}"));
    }
}

fn collect_retired_json_literals(rel: &str, file: &syn::File) -> Vec<String> {
    let mut visitor = RetiredJsonVisitor {
        rel,
        found: Vec::new(),
    };
    for item in &file.items {
        if !is_cfg_test_item(item) {
            visitor.visit_item(item);
        }
    }
    visitor.found
}

struct RetiredJsonVisitor<'a> {
    rel: &'a str,
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for RetiredJsonVisitor<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_lit_str(&mut self, literal: &'ast LitStr) {
        let value = literal.value();
        let trimmed = value.trim();
        if !trimmed.ends_with(".json") || trimmed.contains('\n') {
            return;
        }
        let token = trimmed.split_whitespace().last().unwrap_or(trimmed);
        let file_name = token.rsplit('/').next().unwrap_or(token);
        let is_retired = RETIRED_JSON_FILES
            .iter()
            .any(|retired| *retired == trimmed || *retired == file_name);
        if !is_retired {
            return;
        }
        if RETIRED_JSON_MIGRATION_OWNERS
            .iter()
            .any(|(owner, name)| *owner == self.rel && (*name == file_name || *name == trimmed))
        {
            return;
        }
        self.found.push(format!("{value:?}"));
    }
}

fn collect_adhoc_json_joins(file: &syn::File) -> Vec<String> {
    let mut visitor = AdhocJsonJoinVisitor::default();
    for item in &file.items {
        if !is_cfg_test_item(item) {
            visitor.visit_item(item);
        }
    }
    visitor.found
}

#[derive(Default)]
struct AdhocJsonJoinVisitor {
    found: Vec<String>,
}

impl<'ast> Visit<'ast> for AdhocJsonJoinVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if !is_cfg_test_item(item) {
            visit::visit_item(self, item);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == "join"
            && call.args.len() == 1
            && let Some(Expr::Lit(expr_lit)) = call.args.first()
            && let Lit::Str(lit) = &expr_lit.lit
        {
            let value = lit.value();
            let trimmed = value.trim();
            if trimmed.ends_with(".json") && trimmed != ".json" {
                let token = trimmed.split_whitespace().last().unwrap_or(trimmed);
                let file_name = token.rsplit('/').next().unwrap_or(token);
                if !ALLOWED_EXTERNAL_JSON_NAMES.contains(&file_name) {
                    self.found.push(format!("{value:?}"));
                }
            }
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn load_base_adhoc_json_joins(root: &Path, rel: &str) -> usize {
    let mut candidates = vec![rel.to_string()];
    if let Some(rest) = rel.strip_prefix("crates/sdk/") {
        candidates.push(format!("crates/product/{rest}"));
        candidates.push(format!("crates/product/feature/{rest}"));
    }
    for candidate in candidates {
        let output = Command::new("git")
            .args(["show", &format!("origin/main:{candidate}")])
            .current_dir(root)
            .output()
            .ok();
        let Some(output) = output.filter(|out| out.status.success()) else {
            continue;
        };
        let Ok(source) = String::from_utf8(output.stdout) else {
            continue;
        };
        let Ok(file) = syn::parse_file(&source) else {
            continue;
        };
        return collect_adhoc_json_joins(&file).len();
    }
    0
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
        _ => &[],
    };
    attrs.iter().any(is_cfg_test_attr)
}

fn is_cfg_test_attr(attr: &Attribute) -> bool {
    if !attr.path().is_ident("cfg") {
        return false;
    }
    let tokens = attr.meta.to_token_stream().to_string();
    tokens.contains("test")
}

fn walk_production_sources(dir: &Path, root: &Path, visit: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit);
        } else if path.extension().and_then(|value| value.to_str()) == Some("rs") {
            if name == "tests.rs" || name.ends_with("_test.rs") || name.ends_with("_tests.rs") {
                continue;
            }
            if let Ok(source) = std::fs::read_to_string(&path) {
                let rel = path.strip_prefix(root).unwrap_or(&path);
                visit(rel, &source);
            }
        }
    }
}
