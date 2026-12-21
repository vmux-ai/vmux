use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprLit, Field, File, ImplItem, Item, Lit, Macro, Meta, Stmt, Token,
    TraitItem, Variant,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/sdk_product_gating.baseline";
const GUARD_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/sdk_product_gating.rs";

const ALLOWED_SDK_PRODUCT_MANIFESTS: &[&str] = &[
    "crates/sdk/vmux_api/Cargo.toml",
    "crates/sdk/vmux_ecs/Cargo.toml",
    "crates/sdk/vmux_feature/Cargo.toml",
    "crates/sdk/vmux_git/Cargo.toml",
    "crates/sdk/vmux_i18n/Cargo.toml",
    "crates/sdk/vmux_macro/Cargo.toml",
    "crates/sdk/vmux_transport/Cargo.toml",
    "crates/sdk/vmux_ui/Cargo.toml",
];

#[test]
fn sdk_manifests_do_not_add_product_features() {
    let root = Workspace::current().0;
    let allowed = validate_allowed_manifests(ALLOWED_SDK_PRODUCT_MANIFESTS)
        .expect("ALLOWED_SDK_PRODUCT_MANIFESTS must be sorted and deduplicated");
    let current = collect_sdk_product_manifests(&root);
    let violations = evaluate_manifest_ratchet(&current, &allowed);

    assert!(
        violations.is_empty(),
        "new `product` features or `.../product` dependency activations in crates/sdk/ manifests are forbidden (VMX-949); keep product-only logic in crates/product/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_production_sources_do_not_add_product_feature_gating() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid sdk_product_gating.baseline");
    let current = collect_sdk_product_cfg_sites(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "new `feature = \"product\"` gating in crates/sdk/ production sources is forbidden (VMX-949); move product-specific code to crates/product/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_product_gating_baselines_do_not_grow_beyond_merge_base() {
    let root = Workspace::current().0;
    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base sdk_product_gating.baseline");
        let current_text = fs::read_to_string(root.join(BASELINE_REL_PATH))
            .expect("read sdk_product_gating.baseline");
        let current = parse_baseline(&current_text).expect("valid sdk_product_gating.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }

    if let Some(base_guard) = load_base_file(&root, GUARD_REL_PATH)
        && let Some(base_manifests) = extract_allowed_manifests_from_source(&base_guard)
    {
        let current_manifests = validate_allowed_manifests(ALLOWED_SDK_PRODUCT_MANIFESTS)
            .expect("valid ALLOWED_SDK_PRODUCT_MANIFESTS");
        let added = evaluate_manifest_ratchet(&current_manifests, &base_manifests);
        assert!(
            added.is_empty(),
            "do not add entries to ALLOWED_SDK_PRODUCT_MANIFESTS in {GUARD_REL_PATH}; this list is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn sdk_product_manifest_guard_rejects_new_features_and_allows_shrinking() {
    let feature_table_def = r#"
[package]
name = "vmux_sample"

[features]
product = []
"#;
    assert!(manifest_enables_product_feature(feature_table_def));

    let forwarded_feature = r#"
[package]
name = "vmux_sample"

[features]
host = ["vmux_api/product"]
"#;
    assert!(manifest_enables_product_feature(forwarded_feature));

    let weak_forwarded_feature = r#"
[package]
name = "vmux_sample"

[features]
ui = ["vmux_ecs?/product"]
"#;
    assert!(manifest_enables_product_feature(weak_forwarded_feature));

    let dep_feature = r#"
[package]
name = "vmux_sample"

[dependencies]
vmux_api = { path = "../vmux_api", features = ["contracts", "product"] }
"#;
    assert!(manifest_enables_product_feature(dep_feature));

    let target_dep_feature = r#"
[package]
name = "vmux_sample"

[target.'cfg(unix)'.dependencies]
vmux_api = { path = "../vmux_api", features = ["product"] }
"#;
    assert!(manifest_enables_product_feature(target_dep_feature));

    let clean_manifest = r#"
[package]
name = "vmux_sample"

[features]
default = ["contracts"]
contracts = ["vmux_api/contracts"]
production = []

[dependencies]
vmux_api = { path = "../vmux_api", features = ["contracts"] }
"#;
    assert!(!manifest_enables_product_feature(clean_manifest));

    let baseline = BTreeSet::from([
        "crates/sdk/vmux_api/Cargo.toml".to_string(),
        "crates/sdk/vmux_ui/Cargo.toml".to_string(),
    ]);
    let shrunk = BTreeSet::from(["crates/sdk/vmux_api/Cargo.toml".to_string()]);
    assert!(evaluate_manifest_ratchet(&shrunk, &baseline).is_empty());

    let grown = BTreeSet::from([
        "crates/sdk/vmux_api/Cargo.toml".to_string(),
        "crates/sdk/vmux_new/Cargo.toml".to_string(),
    ]);
    assert_eq!(
        evaluate_manifest_ratchet(&grown, &baseline),
        vec!["crates/sdk/vmux_new/Cargo.toml: unauthorized `product` feature declaration or dependency activation".to_string()]
    );
}

#[test]
fn sdk_product_source_guard_rejects_new_cfg_attributes_and_allows_shrinking() {
    let gated = syn::parse_file(
        r#"
        #![cfg(feature = "product")]

        #[cfg(feature = "product")]
        pub mod a;

        #[cfg(not(feature = "product"))]
        pub mod b;

        #[cfg(all(host, feature = "product"))]
        pub fn host_only() {}

        #[cfg_attr(feature = "product", derive(Debug))]
        pub struct Data;

        #[cfg_attr(all(not(test), feature = "product"), allow(dead_code))]
        pub fn helper() -> bool {
            cfg!(feature = "product")
        }

        #[cfg(any(test, feature = "product"))]
        pub fn sneaky() {}
        "#,
    )
    .expect("parse gated fixture");
    assert_eq!(count_product_feature_cfgs(&gated), 8);

    let clean = syn::parse_file(
        r##"
        #[cfg(feature = "contracts")]
        pub mod contracts;

        #[cfg(feature = "production")]
        pub mod production;

        pub const LITERAL: &str = r#"#[cfg(feature = "product")]"#;

        #[cfg(test)]
        mod tests {
            #[cfg(feature = "product")]
            fn inside_test_mod() {
                let _ = cfg!(feature = "product");
            }
        }

        #[cfg(all(test, feature = "product"))]
        fn test_only_helper() {}

        #[test]
        #[cfg(feature = "product")]
        fn test_fn() {}
        "##,
    )
    .expect("parse clean fixture");
    assert_eq!(count_product_feature_cfgs(&clean), 0);

    let baseline = BTreeMap::from([
        ("crates/sdk/vmux_api/src/lib.rs".to_string(), 2usize),
        ("crates/sdk/vmux_ui/src/lib.rs".to_string(), 5usize),
    ]);
    let shrunk = BTreeMap::from([("crates/sdk/vmux_api/src/lib.rs".to_string(), 1usize)]);
    assert!(evaluate_source_ratchet(&shrunk, &baseline).is_empty());

    let grown_existing = BTreeMap::from([("crates/sdk/vmux_api/src/lib.rs".to_string(), 3usize)]);
    let existing_violations = evaluate_source_ratchet(&grown_existing, &baseline);
    assert_eq!(existing_violations.len(), 1);
    assert!(existing_violations[0].contains("crates/sdk/vmux_api/src/lib.rs"));

    let new_file = BTreeMap::from([("crates/sdk/vmux_new/src/lib.rs".to_string(), 1usize)]);
    let new_violations = evaluate_source_ratchet(&new_file, &baseline);
    assert_eq!(new_violations.len(), 1);
    assert!(new_violations[0].contains("crates/sdk/vmux_new/src/lib.rs"));
}

#[test]
fn sdk_product_baseline_parser_and_growth_check_enforce_strict_ratchet() {
    let base = parse_baseline("crates/sdk/vmux_a/src/lib.rs|3\ncrates/sdk/vmux_b/src/lib.rs|2\n")
        .expect("valid baseline");

    let shrunk = parse_baseline("crates/sdk/vmux_a/src/lib.rs|2\n").expect("valid shrunk");
    assert!(evaluate_baseline_growth(&shrunk, &base).is_empty());

    let grown_count =
        parse_baseline("crates/sdk/vmux_a/src/lib.rs|4\ncrates/sdk/vmux_b/src/lib.rs|2\n")
            .expect("valid grown count");
    assert_eq!(
        evaluate_baseline_growth(&grown_count, &base),
        vec!["crates/sdk/vmux_a/src/lib.rs: baseline count increased from 3 to 4".to_string()]
    );

    let added_file = parse_baseline(
        "crates/sdk/vmux_a/src/lib.rs|3\ncrates/sdk/vmux_b/src/lib.rs|2\ncrates/sdk/vmux_c/src/lib.rs|1\n",
    )
    .expect("valid added file");
    assert_eq!(
        evaluate_baseline_growth(&added_file, &base),
        vec!["crates/sdk/vmux_c/src/lib.rs: new baseline entry (count 1)".to_string()]
    );

    assert!(parse_baseline("crates/sdk/b.rs|1\ncrates/sdk/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/a.rs|1\ncrates/sdk/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/a.rs|0\n").is_err());
    assert!(parse_baseline("crates/sdk/a.rs\n").is_err());

    let guard_fixture = r#"
const ALLOWED_SDK_PRODUCT_MANIFESTS: &[&str] = &[
    "crates/sdk/vmux_api/Cargo.toml",
    "crates/sdk/vmux_ui/Cargo.toml",
];
"#;
    assert_eq!(
        extract_allowed_manifests_from_source(guard_fixture),
        Some(BTreeSet::from([
            "crates/sdk/vmux_api/Cargo.toml".to_string(),
            "crates/sdk/vmux_ui/Cargo.toml".to_string(),
        ]))
    );
}

fn validate_allowed_manifests(entries: &[&str]) -> Result<BTreeSet<String>, String> {
    let mut set = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for &entry in entries {
        if let Some(prev) = previous
            && entry <= prev
        {
            return Err(format!(
                "ALLOWED_SDK_PRODUCT_MANIFESTS must be strictly sorted and deduplicated (`{entry}` after `{prev}`)"
            ));
        }
        previous = Some(entry);
        set.insert(entry.to_string());
    }
    Ok(set)
}

fn collect_sdk_product_manifests(root: &Path) -> BTreeSet<String> {
    let mut manifests = Vec::new();
    collect_manifests(&root.join("crates/sdk"), &mut manifests);
    manifests.sort();

    let mut found = BTreeSet::new();
    for manifest_path in manifests {
        let rel = manifest_path
            .strip_prefix(root)
            .unwrap_or(&manifest_path)
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("crates/sdk/vmux_dx/lints/") {
            continue;
        }
        let Ok(content) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        if manifest_enables_product_feature(&content) {
            found.insert(rel);
        }
    }
    found
}

fn collect_manifests(dir: &Path, out: &mut Vec<PathBuf>) {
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
            if matches!(name, "target" | "patches" | "lints") {
                continue;
            }
            collect_manifests(&path, out);
        } else if name == "Cargo.toml" {
            out.push(path);
        }
    }
}

fn manifest_enables_product_feature(content: &str) -> bool {
    let Ok(table) = toml::from_str::<toml::Table>(content) else {
        return false;
    };
    if let Some(features) = table.get("features").and_then(toml::Value::as_table) {
        for (name, value) in features {
            if name == "product" {
                return true;
            }
            if value.as_array().is_some_and(|entries| {
                entries.iter().any(|item| {
                    item.as_str()
                        .is_some_and(|spec| spec == "product" || spec.ends_with("/product"))
                })
            }) {
                return true;
            }
        }
    }
    if table_enables_product_dep(&table) {
        return true;
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target_table in targets.values().filter_map(toml::Value::as_table) {
            if table_enables_product_dep(target_table) {
                return true;
            }
        }
    }
    false
}

fn table_enables_product_dep(table: &toml::Table) -> bool {
    for section_name in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(section) = table.get(section_name).and_then(toml::Value::as_table) else {
            continue;
        };
        for value in section.values() {
            if value
                .as_table()
                .and_then(|dep| dep.get("features"))
                .and_then(toml::Value::as_array)
                .is_some_and(|features| {
                    features.iter().any(|feat| feat.as_str() == Some("product"))
                })
            {
                return true;
            }
        }
    }
    false
}

fn collect_sdk_product_cfg_sites(root: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates/sdk"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let count = count_product_feature_cfgs(&file);
        if count > 0 {
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            counts.insert(rel, count);
        }
    });
    counts
}

fn count_product_feature_cfgs(file: &File) -> usize {
    let mut visitor = ProductFeatureCfgVisitor { count: 0 };
    visitor.visit_file(file);
    visitor.count
}

struct ProductFeatureCfgVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for ProductFeatureCfgVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let attrs = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => expr_attrs(expr),
            Stmt::Item(_) => &[],
        };
        if is_test_only_cfg(attrs) {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_field(&mut self, field: &'ast Field) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field(self, field);
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if is_test_only_cfg(&variant.attrs) {
            return;
        }
        visit::visit_variant(self, variant);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if is_test_only_cfg(&arm.attrs) {
            return;
        }
        visit::visit_arm(self, arm);
    }

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if attr_meta_references_product_feature(&attr.meta) {
            self.count += 1;
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "cfg")
        {
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            if let Ok(items) = parser.parse2(mac.tokens.clone())
                && items.iter().any(meta_references_product_feature)
            {
                self.count += 1;
            }
        }
    }
}

fn attr_meta_references_product_feature(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("cfg") {
        return items.iter().any(meta_references_product_feature);
    }
    if list.path.is_ident("cfg_attr") {
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return meta_references_product_feature(condition)
            || items
                .iter()
                .skip(1)
                .any(attr_meta_references_product_feature);
    }
    false
}

fn meta_references_product_feature(meta: &Meta) -> bool {
    match meta {
        Meta::NameValue(nv) => {
            if !nv.path.is_ident("feature") {
                return false;
            }
            matches!(
                &nv.value,
                Expr::Lit(ExprLit {
                    lit: Lit::Str(lit),
                    ..
                }) if lit.value() == "product"
            )
        }
        Meta::List(list) => {
            if !list.path.is_ident("all")
                && !list.path.is_ident("any")
                && !list.path.is_ident("not")
            {
                return false;
            }
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let Ok(items) = parser.parse2(list.tokens.clone()) else {
                return false;
            };
            items.iter().any(meta_references_product_feature)
        }
        Meta::Path(_) => false,
    }
}

fn evaluate_manifest_ratchet(
    current: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
) -> Vec<String> {
    current
        .difference(allowed)
        .map(|rel| {
            format!("{rel}: unauthorized `product` feature declaration or dependency activation")
        })
        .collect()
}

fn evaluate_source_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let allowed = baseline.get(rel).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{rel}: found {count} `feature = \"product\"` cfg site(s), baseline allows {allowed}"
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        match base.get(rel).copied() {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(base_count) if count > base_count => violations.push(format!(
                "{rel}: baseline count increased from {base_count} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((path, count_str)) = line.split_once('|') else {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<count>`)",
                index + 1
            ));
        };
        if path.is_empty() || count_str.contains('|') {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<count>`)",
                index + 1
            ));
        }
        let count: usize = count_str.parse().map_err(|_| {
            format!(
                "line {}: invalid count `{count_str}` in `{line}`",
                index + 1
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{path}`",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && path <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{path}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(path);
        entries.insert(path.to_string(), count);
    }
    Ok(entries)
}

fn extract_allowed_manifests_from_source(source: &str) -> Option<BTreeSet<String>> {
    let file = syn::parse_file(source).ok()?;
    for item in file.items {
        let Item::Const(item_const) = item else {
            continue;
        };
        if item_const.ident != "ALLOWED_SDK_PRODUCT_MANIFESTS" {
            continue;
        }
        let Expr::Reference(reference) = item_const.expr.as_ref() else {
            return None;
        };
        let Expr::Array(array) = reference.expr.as_ref() else {
            return None;
        };
        let mut manifests = BTreeSet::new();
        for elem in &array.elems {
            if let Expr::Lit(ExprLit {
                lit: Lit::Str(lit), ..
            }) = elem
            {
                manifests.insert(lit.value());
            }
        }
        return Some(manifests);
    }
    None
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

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(node) => &node.attrs,
        Item::Enum(node) => &node.attrs,
        Item::ExternCrate(node) => &node.attrs,
        Item::Fn(node) => &node.attrs,
        Item::ForeignMod(node) => &node.attrs,
        Item::Impl(node) => &node.attrs,
        Item::Macro(node) => &node.attrs,
        Item::Mod(node) => &node.attrs,
        Item::Static(node) => &node.attrs,
        Item::Struct(node) => &node.attrs,
        Item::Trait(node) => &node.attrs,
        Item::TraitAlias(node) => &node.attrs,
        Item::Type(node) => &node.attrs,
        Item::Union(node) => &node.attrs,
        Item::Use(node) => &node.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(node) => &node.attrs,
        ImplItem::Fn(node) => &node.attrs,
        ImplItem::Type(node) => &node.attrs,
        ImplItem::Macro(node) => &node.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(node) => &node.attrs,
        TraitItem::Fn(node) => &node.attrs,
        TraitItem::Type(node) => &node.attrs,
        TraitItem::Macro(node) => &node.attrs,
        _ => &[],
    }
}

fn expr_attrs(expr: &Expr) -> &[Attribute] {
    match expr {
        Expr::Block(node) => &node.attrs,
        Expr::Call(node) => &node.attrs,
        Expr::If(node) => &node.attrs,
        Expr::Loop(node) => &node.attrs,
        Expr::Macro(node) => &node.attrs,
        Expr::Match(node) => &node.attrs,
        Expr::MethodCall(node) => &node.attrs,
        Expr::Return(node) => &node.attrs,
        _ => &[],
    }
}

fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        items.len() == 1 && cfg_requires_test(&items[0])
    })
}

fn cfg_requires_test(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("not") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("all") {
        return items.iter().any(cfg_requires_test);
    }
    if list.path.is_ident("any") {
        return !items.is_empty() && items.iter().all(cfg_requires_test);
    }
    false
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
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
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches" | "lints"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
            continue;
        }
        if !name.ends_with(".rs")
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
