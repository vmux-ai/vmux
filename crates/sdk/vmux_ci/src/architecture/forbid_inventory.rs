use std::collections::BTreeMap;
#[cfg(any(feature = "ci-syntax", test))]
use std::collections::BTreeSet;
use std::path::Path;

#[cfg(any(feature = "ci-syntax", test))]
use proc_macro2::{TokenStream, TokenTree};
#[cfg(any(feature = "ci-syntax", test))]
use syn::visit::{self, Visit};
#[cfg(any(feature = "ci-syntax", test))]
use syn::{ExprPath, ImplItem, Item, ItemFn, ItemMod, ItemUse, Macro, Stmt, UseTree};

use crate::Result;

use super::scope::PathScope;
use super::spec::{ForbidInventoryRule, LayerSpec};
#[cfg(any(feature = "ci-syntax", test))]
use super::syntax::{CfgTestCheck, ImplItemAttrs, ItemAttrs};
use super::walk::WorkspaceWalker;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InventoryUsageCounts {
    pub submit: usize,
    pub collect: usize,
    pub iter: usize,
}

pub struct ForbidInventoryScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    rule: &'a ForbidInventoryRule,
}

impl<'a> ForbidInventoryScanner<'a> {
    pub fn new(
        root: &'a Path,
        layers: &'a LayerSpec,
        rule: &'a ForbidInventoryRule,
    ) -> Result<Self> {
        let scope = PathScope::new(layers, &rule.crate_globs, &rule.layers, &rule.exclude_globs)?;
        Ok(Self { root, scope, rule })
    }

    pub fn scan(&self) -> Result<BTreeMap<String, usize>> {
        let mut counts = BTreeMap::new();
        if self.rule.checks_manifests() {
            let manifests = WorkspaceWalker::new(self.root).collect_manifests();
            for path in manifests {
                let rel = WorkspaceWalker::new(self.root).rel_path(&path);
                if !self.scope.matches(&rel) {
                    continue;
                }
                let Ok(content) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                    &path,
                    16 * 1024 * 1024,
                ) else {
                    continue;
                };
                if self.scan_manifest(&content) {
                    counts.insert(rel, 1);
                }
            }
        }
        if self.rule.checks_sources() {
            self.scan_workspace_sources(&mut counts)?;
        }
        Ok(counts)
    }

    pub fn scan_manifest(&self, content: &str) -> bool {
        ManifestInventoryChecker(content).declares_inventory()
    }

    #[cfg(any(feature = "ci-syntax", test))]
    pub fn scan_source(&self, source: &str) -> InventoryUsageCounts {
        let Ok(file) = syn::parse_file(source) else {
            return InventoryUsageCounts::default();
        };
        let mut visitor = InventoryUsageVisitor::new();
        visitor.visit_file(&file);
        visitor.counts
    }

    #[cfg(any(feature = "ci-syntax", test))]
    fn scan_workspace_sources(&self, counts: &mut BTreeMap<String, usize>) -> Result<()> {
        let sources = WorkspaceWalker::new(self.root).collect_production_sources(self.root, false);
        for path in sources {
            let rel = WorkspaceWalker::new(self.root).rel_path(&path);
            if !self.scope.matches(&rel) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            let usage = self.scan_source(&source);
            if usage.submit > 0 {
                counts.insert(format!("{rel}::submit"), usage.submit);
            }
            if usage.collect > 0 {
                counts.insert(format!("{rel}::collect"), usage.collect);
            }
            if usage.iter > 0 {
                counts.insert(format!("{rel}::iter"), usage.iter);
            }
        }
        Ok(())
    }

    #[cfg(not(any(feature = "ci-syntax", test)))]
    fn scan_workspace_sources(&self, _counts: &mut BTreeMap<String, usize>) -> Result<()> {
        Err("ForbidInventory source scanning requires the `ci-syntax` feature on `vmux_ci`".into())
    }
}

struct ManifestInventoryChecker<'a>(&'a str);

impl ManifestInventoryChecker<'_> {
    fn declares_inventory(&self) -> bool {
        let Ok(table) = toml::from_str::<toml::Table>(self.0) else {
            return false;
        };
        if Self::table_has_inventory_dep(&table) {
            return true;
        }
        if let Some(workspace) = table.get("workspace").and_then(toml::Value::as_table)
            && Self::table_has_inventory_dep(workspace)
        {
            return true;
        }
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            for target_table in targets.values().filter_map(toml::Value::as_table) {
                if Self::table_has_inventory_dep(target_table) {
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
}

#[cfg(any(feature = "ci-syntax", test))]
struct InventoryUsageVisitor {
    inventory_aliases: BTreeSet<String>,
    direct_submit_aliases: BTreeSet<String>,
    direct_collect_aliases: BTreeSet<String>,
    direct_iter_aliases: BTreeSet<String>,
    glob_imported_inventory: bool,
    counts: InventoryUsageCounts,
}

#[cfg(any(feature = "ci-syntax", test))]
impl InventoryUsageVisitor {
    fn new() -> Self {
        Self {
            inventory_aliases: BTreeSet::from(["inventory".to_string()]),
            direct_submit_aliases: BTreeSet::new(),
            direct_collect_aliases: BTreeSet::new(),
            direct_iter_aliases: BTreeSet::new(),
            glob_imported_inventory: false,
            counts: InventoryUsageCounts::default(),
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
                    let local = ident.clone();
                    self.record_member_alias(&ident, local);
                }
            }
            UseTree::Rename(rename) => {
                let source = rename.ident.to_string();
                let local = rename.rename.to_string();
                if source == "inventory" && !Self::is_local_module_prefix(prefix) {
                    self.inventory_aliases.insert(local);
                } else if self.is_inventory_parent(prefix) {
                    self.record_member_alias(source.as_str(), local);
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

    fn record_member_alias(&mut self, source: &str, local: String) {
        match source {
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

    fn is_inventory_parent(&self, prefix: &[String]) -> bool {
        !Self::is_local_module_prefix(prefix)
            && prefix
                .last()
                .is_some_and(|segment| self.inventory_aliases.contains(segment))
    }

    fn is_local_module_prefix(prefix: &[String]) -> bool {
        matches!(
            prefix.first().map(String::as_str),
            Some("crate" | "super" | "self")
        )
    }
}

#[cfg(any(feature = "ci-syntax", test))]
struct MacroTokenScanner<'a> {
    inventory_aliases: &'a BTreeSet<String>,
    counts: &'a mut InventoryUsageCounts,
}

#[cfg(any(feature = "ci-syntax", test))]
impl MacroTokenScanner<'_> {
    fn scan(&mut self, stream: TokenStream) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let mut index = 0;
        while index < tokens.len() {
            if let TokenTree::Group(group) = &tokens[index] {
                self.scan(group.stream());
                index += 1;
                continue;
            }
            if let Some(TokenTree::Ident(owner)) = tokens.get(index)
                && self.inventory_aliases.contains(&owner.to_string())
                && Self::is_punct(tokens.get(index + 1), ':')
                && Self::is_punct(tokens.get(index + 2), ':')
                && let Some(TokenTree::Ident(member)) = tokens.get(index + 3)
            {
                let member_name = member.to_string();
                if matches!(member_name.as_str(), "submit" | "collect")
                    && Self::is_punct(tokens.get(index + 4), '!')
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

    fn is_punct(token: Option<&TokenTree>, ch: char) -> bool {
        matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == ch)
    }
}

#[cfg(any(feature = "ci-syntax", test))]
impl<'ast> Visit<'ast> for InventoryUsageVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if CfgTestCheck(ItemAttrs(item).get()).is_test_only() {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        let check = CfgTestCheck(&func.attrs);
        if check.is_test_only() || check.has_test_attr() {
            return;
        }
        visit::visit_item_fn(self, func);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let check = CfgTestCheck(ImplItemAttrs(item).get());
        if check.is_test_only() || check.has_test_attr() {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if CfgTestCheck(&module.attrs).is_test_only() {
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
        if CfgTestCheck(&item.attrs).is_test_only() {
            return;
        }
        let mut prefix = Vec::new();
        self.record_use_tree(&mut prefix, &item.tree);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if let Stmt::Macro(stmt_macro) = stmt
            && CfgTestCheck(&stmt_macro.attrs).is_test_only()
        {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let segments: Vec<String> = mac
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        if let Some((last, rest)) = segments.split_last() {
            let matches_parent = self.is_inventory_parent(rest);
            let is_direct_submit = rest.is_empty()
                && (self.direct_submit_aliases.contains(last)
                    || (self.glob_imported_inventory && last == "submit"));
            let is_direct_collect = rest.is_empty()
                && (self.direct_collect_aliases.contains(last)
                    || (self.glob_imported_inventory && last == "collect"));
            if (matches_parent && last == "submit") || is_direct_submit {
                self.counts.submit += 1;
                return;
            }
            if (matches_parent && last == "collect") || is_direct_collect {
                self.counts.collect += 1;
                return;
            }
        }
        let mut scanner = MacroTokenScanner {
            inventory_aliases: &self.inventory_aliases,
            counts: &mut self.counts,
        };
        scanner.scan(mac.tokens.clone());
    }

    fn visit_expr_path(&mut self, expr: &'ast ExprPath) {
        let segments: Vec<String> = expr
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        if let Some((last, rest)) = segments.split_last() {
            let matches_parent = self.is_inventory_parent(rest);
            let is_direct_iter = rest.is_empty()
                && (self.direct_iter_aliases.contains(last)
                    || (self.glob_imported_inventory && last == "iter"));
            if (matches_parent && last == "iter") || is_direct_iter {
                self.counts.iter += 1;
            }
        }
        visit::visit_expr_path(self, expr);
    }
}
