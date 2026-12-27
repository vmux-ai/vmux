use std::collections::{BTreeMap, BTreeSet};

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprLit, Field, File, ImplItem, Item, Lit, Macro, Meta, Stmt, Token,
    TraitItem, Variant,
};

use super::support::ast::{
    cfg_requires_test, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs, stmt_attrs,
    trait_item_attrs,
};
use super::support::workspace_index;

const GUARD_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/sdk_product_gating.rs";

const ALLOWED_SDK_PRODUCT_MANIFESTS: &[&str] = &[
    "crates/sdk/vmux_api/Cargo.toml",
    "crates/sdk/vmux_ecs/Cargo.toml",
    "crates/sdk/vmux_i18n/Cargo.toml",
    "crates/sdk/vmux_ui/Cargo.toml",
];

#[test]
fn sdk_manifests_do_not_add_product_features() {
    let allowed = validate_allowed_manifests(ALLOWED_SDK_PRODUCT_MANIFESTS)
        .expect("ALLOWED_SDK_PRODUCT_MANIFESTS must be sorted and deduplicated");
    let current = collect_sdk_product_manifests();
    let violations = evaluate_manifest_ratchet(&current, &allowed);

    assert!(
        violations.is_empty(),
        "new `product` features or `.../product` dependency activations in crates/sdk/ manifests are forbidden (VMX-949); keep product-only logic in crates/product/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_production_sources_do_not_add_product_feature_gating() {
    let violations: Vec<String> = collect_sdk_product_cfg_sites()
        .into_iter()
        .map(|(rel, count)| format!("{rel}: found {count} `feature = \"product\"` cfg site(s)"))
        .collect();

    assert!(
        violations.is_empty(),
        "new `feature = \"product\"` gating in crates/sdk/ production sources is forbidden (VMX-949); move product-specific code to crates/product/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_product_gating_baselines_do_not_grow_beyond_merge_base() {
    if let Some(base_guard) = workspace_index().load_base_file(GUARD_REL_PATH)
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
    assert!(manifest_enables_product_feature_str(feature_table_def));

    let forwarded_feature = r#"
[package]
name = "vmux_sample"

[features]
host = ["vmux_api/product"]
"#;
    assert!(manifest_enables_product_feature_str(forwarded_feature));

    let weak_forwarded_feature = r#"
[package]
name = "vmux_sample"

[features]
ui = ["vmux_ecs?/product"]
"#;
    assert!(manifest_enables_product_feature_str(weak_forwarded_feature));

    let dep_feature = r#"
[package]
name = "vmux_sample"

[dependencies]
vmux_api = { path = "../vmux_api", features = ["contracts", "product"] }
"#;
    assert!(manifest_enables_product_feature_str(dep_feature));

    let target_dep_feature = r#"
[package]
name = "vmux_sample"

[target.'cfg(unix)'.dependencies]
vmux_api = { path = "../vmux_api", features = ["product"] }
"#;
    assert!(manifest_enables_product_feature_str(target_dep_feature));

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
    assert!(!manifest_enables_product_feature_str(clean_manifest));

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

#[test]
fn sdk_product_source_guard_rejects_new_cfg_attributes_and_ignores_clean_and_tests() {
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

fn collect_sdk_product_manifests() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for manifest in workspace_index().manifests() {
        if !manifest.is_sdk || manifest.is_lints {
            continue;
        }
        if manifest_enables_product_feature(&manifest.table) {
            found.insert(manifest.rel_path.clone());
        }
    }
    found
}

fn manifest_enables_product_feature_str(content: &str) -> bool {
    let Ok(table) = toml::from_str::<toml::Table>(content) else {
        return false;
    };
    manifest_enables_product_feature(&table)
}

fn manifest_enables_product_feature(table: &toml::Table) -> bool {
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
    if table_enables_product_dep(table) {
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

fn collect_sdk_product_cfg_sites() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for entry in workspace.all_files() {
            if !entry.meta.is_sdk
                || (!entry.meta.is_production_source && !entry.meta.is_production_build_script)
            {
                continue;
            }
            if let Ok(file) = entry.parsed {
                let count = count_product_feature_cfgs(file);
                if count > 0 {
                    counts.insert(entry.meta.rel_path.clone(), count);
                }
            }
        }
        counts
    })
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
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_item(self, item);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_trait_item(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if !is_test_only_cfg(stmt_attrs(stmt)) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_field(&mut self, field: &'ast Field) {
        if !is_test_only_cfg(&field.attrs) {
            visit::visit_field(self, field);
        }
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if !is_test_only_cfg(&variant.attrs) {
            visit::visit_variant(self, variant);
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !is_test_only_cfg(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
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
