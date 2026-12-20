use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, ExprPath, ImplItem, Item, ItemFn, ItemMod, ItemUse, Macro, Meta, Path as SynPath,
    Stmt, Token, UseTree,
};

use super::Workspace;

const FROZEN_INVENTORY_MANIFESTS: &[&str] = &[
    "crates/product/feature/vmux_command/Cargo.toml",
    "crates/product/feature/vmux_extension/Cargo.toml",
    "crates/product/feature/vmux_tool/Cargo.toml",
    "crates/sdk/vmux_feature/Cargo.toml",
];

const FROZEN_INVENTORY_SITES: &[(&str, InventoryCounts)] = &[
    (
        "crates/product/app/vmux_cli/src/agent/route.rs",
        InventoryCounts::new(0, 0, 1),
    ),
    (
        "crates/product/feature/vmux_command/src/core/definition.rs",
        InventoryCounts::new(0, 2, 3),
    ),
    (
        "crates/product/feature/vmux_extension/src/host/method.rs",
        InventoryCounts::new(0, 1, 1),
    ),
    (
        "crates/product/feature/vmux_tool/src/registry.rs",
        InventoryCounts::new(0, 1, 1),
    ),
    (
        "crates/sdk/vmux_feature/src/binding.rs",
        InventoryCounts::new(0, 2, 0),
    ),
    (
        "crates/sdk/vmux_feature/src/cli.rs",
        InventoryCounts::new(0, 1, 0),
    ),
    (
        "crates/sdk/vmux_feature/src/registry.rs",
        InventoryCounts::new(0, 0, 2),
    ),
    (
        "crates/sdk/vmux_macro/src/cli_command.rs",
        InventoryCounts::new(1, 0, 0),
    ),
    (
        "crates/sdk/vmux_macro/src/command.rs",
        InventoryCounts::new(3, 0, 0),
    ),
    (
        "crates/sdk/vmux_macro/src/command/expand.rs",
        InventoryCounts::new(3, 0, 0),
    ),
    (
        "crates/sdk/vmux_macro/src/extension_method.rs",
        InventoryCounts::new(1, 0, 0),
    ),
    (
        "crates/sdk/vmux_macro/src/manifest_gen.rs",
        InventoryCounts::new(1, 0, 0),
    ),
    (
        "crates/sdk/vmux_macro/src/page.rs",
        InventoryCounts::new(2, 0, 0),
    ),
    (
        "crates/sdk/vmux_macro/src/tool_input.rs",
        InventoryCounts::new(1, 0, 0),
    ),
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct InventoryCounts {
    submit: usize,
    collect: usize,
    iter: usize,
}

impl InventoryCounts {
    const fn new(submit: usize, collect: usize, iter: usize) -> Self {
        Self {
            submit,
            collect,
            iter,
        }
    }

    fn is_empty(self) -> bool {
        self.submit == 0 && self.collect == 0 && self.iter == 0
    }

    fn exceeds(self, allowed: Self) -> bool {
        self.submit > allowed.submit || self.collect > allowed.collect || self.iter > allowed.iter
    }
}

#[test]
fn workspace_manifests_do_not_add_inventory_dependencies() {
    let root = Workspace::current().0;
    let mut manifests = Vec::new();
    let root_manifest = root.join("Cargo.toml");
    if root_manifest.is_file() {
        manifests.push(root_manifest);
    }
    collect_manifests(&root.join("crates"), &mut manifests);
    manifests.sort();

    let mut current = BTreeSet::new();
    for manifest_path in manifests {
        let rel = manifest_path
            .strip_prefix(&root)
            .unwrap_or(&manifest_path)
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("crates/sdk/vmux_dx/lints/") {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        if manifest_declares_inventory(&source) {
            current.insert(rel);
        }
    }

    let baseline: BTreeSet<String> = FROZEN_INVENTORY_MANIFESTS
        .iter()
        .map(|entry| (*entry).to_string())
        .collect();
    let violations = evaluate_manifest_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "new `inventory` crate dependencies are forbidden; use App-scoped AppExt registration instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_sources_do_not_add_inventory_registry_usages() {
    let root = Workspace::current().0;
    let mut current = BTreeMap::new();
    walk_production_sources(&root.join("crates"), &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let counts = count_inventory_usages(&file);
        if !counts.is_empty() {
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            current.insert(rel, counts);
        }
    });

    let baseline: BTreeMap<String, InventoryCounts> = FROZEN_INVENTORY_SITES
        .iter()
        .map(|(path, counts)| ((*path).to_string(), *counts))
        .collect();
    let violations = evaluate_usage_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "new link-time `inventory::submit!`, `inventory::collect!`, or `inventory::iter` usages are forbidden; use App-scoped AppExt registration instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn inventory_manifest_guard_rejects_new_deps_and_allows_shrinking() {
    let direct_dep = r#"
[package]
name = "vmux_sample"

[dependencies]
inventory = "0.3"
"#;
    assert!(manifest_declares_inventory(direct_dep));

    let renamed_dep = r#"
[package]
name = "vmux_sample"

[target.'cfg(unix)'.dependencies]
registry = { package = "inventory", version = "0.3" }
"#;
    assert!(manifest_declares_inventory(renamed_dep));

    let clean_manifest = r#"
[package]
name = "vmux_sample"

[dependencies]
bevy_app = { workspace = true }
bevy_ecs = { workspace = true }
"#;
    assert!(!manifest_declares_inventory(clean_manifest));

    let baseline: BTreeSet<String> = [
        "crates/product/feature/vmux_command/Cargo.toml".to_string(),
        "crates/product/feature/vmux_tool/Cargo.toml".to_string(),
    ]
    .into_iter()
    .collect();

    let shrunk: BTreeSet<String> = ["crates/product/feature/vmux_command/Cargo.toml".to_string()]
        .into_iter()
        .collect();
    assert!(evaluate_manifest_ratchet(&shrunk, &baseline).is_empty());

    let grown: BTreeSet<String> = [
        "crates/product/feature/vmux_command/Cargo.toml".to_string(),
        "crates/product/feature/vmux_sample/Cargo.toml".to_string(),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        evaluate_manifest_ratchet(&grown, &baseline),
        vec!["crates/product/feature/vmux_sample/Cargo.toml: unauthorized `inventory` dependency"]
    );
}

#[test]
fn inventory_usage_guard_rejects_new_sites_allows_shrinking_and_accepts_app_registration() {
    let bad_source = syn::parse_file(
        r#"
        use vmux_feature::__private::inventory as link_registry;

        inventory::collect!(MyBinding);
        link_registry::submit! { MyBinding }

        fn load() {
            for item in inventory::iter::<MyBinding> {
                let _ = item;
            }
        }

        fn expand() -> proc_macro2::TokenStream {
            quote::quote! {
                ::vmux_feature::__private::inventory::submit! { MyBinding }
            }
        }
        "#,
    )
    .unwrap();
    let bad_counts = count_inventory_usages(&bad_source);
    assert_eq!(bad_counts, InventoryCounts::new(2, 1, 1));

    let baseline: BTreeMap<String, InventoryCounts> = [
        (
            "crates/sdk/vmux_feature/src/binding.rs".to_string(),
            InventoryCounts::new(0, 2, 0),
        ),
        (
            "crates/product/feature/vmux_tool/src/registry.rs".to_string(),
            InventoryCounts::new(0, 1, 1),
        ),
    ]
    .into_iter()
    .collect();

    let mut shrunk = BTreeMap::new();
    shrunk.insert(
        "crates/sdk/vmux_feature/src/binding.rs".to_string(),
        InventoryCounts::new(0, 1, 0),
    );
    assert!(evaluate_usage_ratchet(&shrunk, &baseline).is_empty());

    let mut new_file = shrunk.clone();
    new_file.insert(
        "crates/product/feature/vmux_sample/src/registry.rs".to_string(),
        bad_counts,
    );
    let new_file_violations = evaluate_usage_ratchet(&new_file, &baseline);
    assert_eq!(new_file_violations.len(), 1);
    assert!(
        new_file_violations[0].contains("crates/product/feature/vmux_sample/src/registry.rs"),
        "unexpected violation: {:?}",
        new_file_violations
    );

    let mut grown_existing = BTreeMap::new();
    grown_existing.insert(
        "crates/sdk/vmux_feature/src/binding.rs".to_string(),
        InventoryCounts::new(0, 3, 0),
    );
    let grown_violations = evaluate_usage_ratchet(&grown_existing, &baseline);
    assert_eq!(grown_violations.len(), 1);
    assert!(grown_violations[0].contains("crates/sdk/vmux_feature/src/binding.rs"));

    let app_scoped_registration = syn::parse_file(
        r#"
        use bevy_app::{App, Plugin};
        use crate::inventory::Catalog;

        pub trait SampleRegistryAppExt {
            fn register_sample_binding(&mut self, binding: SampleBinding) -> &mut Self;
        }

        impl SampleRegistryAppExt for App {
            fn register_sample_binding(&mut self, binding: SampleBinding) -> &mut Self {
                self.world_mut().spawn(binding);
                self
            }
        }

        pub struct SamplePlugin;

        impl Plugin for SamplePlugin {
            fn build(&self, app: &mut App) {
                app.register_sample_binding(SampleBinding);
                let _ = Catalog::default();
                let _ = crate::inventory::iter();
            }
        }

        #[cfg(test)]
        mod tests {
            inventory::submit! { SampleBinding }

            #[test]
            fn test_only_iter() {
                for _ in inventory::iter::<SampleBinding> {}
            }
        }
        "#,
    )
    .unwrap();
    let app_scoped_counts = count_inventory_usages(&app_scoped_registration);
    assert_eq!(app_scoped_counts, InventoryCounts::default());
    assert!(evaluate_usage_ratchet(&BTreeMap::new(), &baseline).is_empty());
}

fn evaluate_manifest_ratchet(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> Vec<String> {
    current
        .difference(baseline)
        .map(|rel| format!("{rel}: unauthorized `inventory` dependency"))
        .collect()
}

fn evaluate_usage_ratchet(
    current: &BTreeMap<String, InventoryCounts>,
    baseline: &BTreeMap<String, InventoryCounts>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, counts) in current {
        let allowed = baseline.get(rel).copied().unwrap_or_default();
        if counts.exceeds(allowed) {
            violations.push(format!(
                "{rel}: inventory usages (submit={}, collect={}, iter={}) exceed frozen baseline (submit={}, collect={}, iter={})",
                counts.submit,
                counts.collect,
                counts.iter,
                allowed.submit,
                allowed.collect,
                allowed.iter
            ));
        }
    }
    violations
}

fn manifest_declares_inventory(manifest_source: &str) -> bool {
    let Ok(table) = toml::from_str::<toml::Table>(manifest_source) else {
        return false;
    };
    if table_has_inventory_dep(&table) {
        return true;
    }
    if let Some(workspace) = table.get("workspace").and_then(toml::Value::as_table)
        && table_has_inventory_dep(workspace)
    {
        return true;
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target_table in targets.values().filter_map(toml::Value::as_table) {
            if table_has_inventory_dep(target_table) {
                return true;
            }
        }
    }
    false
}

fn table_has_inventory_dep(table: &toml::Table) -> bool {
    for section_name in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(section) = table.get(section_name).and_then(toml::Value::as_table) else {
            continue;
        };
        for (key, value) in section {
            if key == "inventory" {
                return true;
            }
            if value
                .as_table()
                .and_then(|dep| dep.get("package"))
                .and_then(toml::Value::as_str)
                == Some("inventory")
            {
                return true;
            }
        }
    }
    false
}

fn count_inventory_usages(file: &syn::File) -> InventoryCounts {
    let mut visitor = InventoryUsageVisitor::new();
    visitor.visit_file(file);
    visitor.counts
}

struct InventoryUsageVisitor {
    inventory_aliases: BTreeSet<String>,
    direct_submit_aliases: BTreeSet<String>,
    direct_collect_aliases: BTreeSet<String>,
    direct_iter_aliases: BTreeSet<String>,
    glob_imported_inventory: bool,
    counts: InventoryCounts,
}

impl InventoryUsageVisitor {
    fn new() -> Self {
        let mut inventory_aliases = BTreeSet::new();
        inventory_aliases.insert("inventory".to_string());
        Self {
            inventory_aliases,
            direct_submit_aliases: BTreeSet::new(),
            direct_collect_aliases: BTreeSet::new(),
            direct_iter_aliases: BTreeSet::new(),
            glob_imported_inventory: false,
            counts: InventoryCounts::default(),
        }
    }

    fn record_use_tree(&mut self, prefix: &mut Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.record_use_tree(prefix, &path.tree);
                prefix.pop();
            }
            UseTree::Name(name) => {
                let ident = name.ident.to_string();
                if self.is_inventory_parent(prefix) {
                    match ident.as_str() {
                        "submit" => {
                            self.direct_submit_aliases.insert(ident);
                        }
                        "collect" => {
                            self.direct_collect_aliases.insert(ident);
                        }
                        "iter" => {
                            self.direct_iter_aliases.insert(ident);
                        }
                        _ => {}
                    }
                }
            }
            UseTree::Rename(rename) => {
                let source = rename.ident.to_string();
                let local = rename.rename.to_string();
                if source == "inventory" && !is_local_module_prefix(prefix) {
                    self.inventory_aliases.insert(local);
                } else if self.is_inventory_parent(prefix) {
                    match source.as_str() {
                        "submit" => {
                            self.direct_submit_aliases.insert(local);
                        }
                        "collect" => {
                            self.direct_collect_aliases.insert(local);
                        }
                        "iter" => {
                            self.direct_iter_aliases.insert(local);
                        }
                        _ => {}
                    }
                }
            }
            UseTree::Glob(_) => {
                if self.is_inventory_parent(prefix) {
                    self.glob_imported_inventory = true;
                }
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.record_use_tree(prefix, item);
                }
            }
        }
    }

    fn is_inventory_parent(&self, prefix: &[String]) -> bool {
        !is_local_module_prefix(prefix)
            && prefix
                .last()
                .is_some_and(|segment| self.inventory_aliases.contains(segment))
    }

    fn scan_macro_tokens(&mut self, stream: TokenStream) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let mut index = 0;
        while index < tokens.len() {
            if let TokenTree::Group(group) = &tokens[index] {
                self.scan_macro_tokens(group.stream());
                index += 1;
                continue;
            }
            if let Some(TokenTree::Ident(owner)) = tokens.get(index)
                && self.inventory_aliases.contains(&owner.to_string())
                && is_colon_punct(tokens.get(index + 1))
                && is_colon_punct(tokens.get(index + 2))
                && let Some(TokenTree::Ident(member)) = tokens.get(index + 3)
            {
                let member_name = member.to_string();
                if matches!(member_name.as_str(), "submit" | "collect")
                    && is_bang_punct(tokens.get(index + 4))
                {
                    if member_name == "submit" {
                        self.counts.submit += 1;
                    } else {
                        self.counts.collect += 1;
                    }
                    index += 5;
                    continue;
                }
                if member_name == "iter" {
                    self.counts.iter += 1;
                    index += 4;
                    continue;
                }
            }
            index += 1;
        }
    }
}

impl<'ast> Visit<'ast> for InventoryUsageVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if is_cfg_test(item_attrs(item)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        if is_cfg_test(&func.attrs) || has_test_attr(&func.attrs) {
            return;
        }
        visit::visit_item_fn(self, func);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if is_cfg_test(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if is_cfg_test(&module.attrs) {
            return;
        }
        let saved_aliases = self.inventory_aliases.clone();
        let saved_submit = self.direct_submit_aliases.clone();
        let saved_collect = self.direct_collect_aliases.clone();
        let saved_iter = self.direct_iter_aliases.clone();
        let saved_glob = self.glob_imported_inventory;
        visit::visit_item_mod(self, module);
        self.inventory_aliases = saved_aliases;
        self.direct_submit_aliases = saved_submit;
        self.direct_collect_aliases = saved_collect;
        self.direct_iter_aliases = saved_iter;
        self.glob_imported_inventory = saved_glob;
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        if is_cfg_test(&item.attrs) {
            return;
        }
        let mut prefix = Vec::new();
        self.record_use_tree(&mut prefix, &item.tree);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if let Stmt::Macro(stmt_macro) = stmt
            && is_cfg_test(&stmt_macro.attrs)
        {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let segments = path_segments(&mac.path);
        if let Some((last, rest)) = segments.split_last() {
            let matches_inventory_parent = !is_local_module_prefix(rest)
                && rest
                    .last()
                    .is_some_and(|parent| self.inventory_aliases.contains(parent));
            let is_direct_submit = rest.is_empty()
                && (self.direct_submit_aliases.contains(last)
                    || (self.glob_imported_inventory && last == "submit"));
            let is_direct_collect = rest.is_empty()
                && (self.direct_collect_aliases.contains(last)
                    || (self.glob_imported_inventory && last == "collect"));
            if (matches_inventory_parent && last == "submit") || is_direct_submit {
                self.counts.submit += 1;
                return;
            }
            if (matches_inventory_parent && last == "collect") || is_direct_collect {
                self.counts.collect += 1;
                return;
            }
        }
        self.scan_macro_tokens(mac.tokens.clone());
    }

    fn visit_expr_path(&mut self, expr: &'ast ExprPath) {
        let segments = path_segments(&expr.path);
        if let Some((last, rest)) = segments.split_last() {
            let matches_inventory_parent = !is_local_module_prefix(rest)
                && rest
                    .last()
                    .is_some_and(|parent| self.inventory_aliases.contains(parent));
            let is_direct_iter = rest.is_empty()
                && (self.direct_iter_aliases.contains(last)
                    || (self.glob_imported_inventory && last == "iter"));
            if (matches_inventory_parent && last == "iter") || is_direct_iter {
                self.counts.iter += 1;
            }
        }
        visit::visit_expr_path(self, expr);
    }
}

fn path_segments(path: &SynPath) -> Vec<String> {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect()
}

fn is_local_module_prefix(prefix: &[String]) -> bool {
    matches!(
        prefix.first().map(String::as_str),
        Some("crate" | "super" | "self")
    )
}

fn is_colon_punct(token: Option<&TokenTree>) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == ':')
}

fn is_bang_punct(token: Option<&TokenTree>) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == '!')
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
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
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(i) => &i.attrs,
        ImplItem::Fn(i) => &i.attrs,
        ImplItem::Type(i) => &i.attrs,
        ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("test"))
}

fn is_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(nested) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        nested.iter().any(cfg_meta_requires_test)
    })
}

fn cfg_meta_requires_test(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("test"),
        Meta::List(list) => {
            if list.path.is_ident("not") {
                return false;
            }
            if !list.path.is_ident("all") && !list.path.is_ident("any") {
                return false;
            }
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let Ok(nested) = parser.parse2(list.tokens.clone()) else {
                return false;
            };
            nested.iter().any(cfg_meta_requires_test)
        }
        Meta::NameValue(_) => false,
    }
}

fn collect_manifests(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "patches") {
                continue;
            }
            collect_manifests(&path, out);
        } else if name == "Cargo.toml" {
            out.push(path);
        }
    }
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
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
        if let Ok(source) = std::fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
