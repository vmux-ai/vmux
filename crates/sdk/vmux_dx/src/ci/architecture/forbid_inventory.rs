use std::collections::BTreeMap;
#[cfg(any(feature = "ci-syntax", test))]
use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};

#[cfg(any(feature = "ci-syntax", test))]
use proc_macro2::{TokenStream, TokenTree};
#[cfg(any(feature = "ci-syntax", test))]
use syn::visit::{self, Visit};
#[cfg(any(feature = "ci-syntax", test))]
use syn::{Attribute, ExprPath, ImplItem, Item, ItemFn, ItemMod, ItemUse, Macro, Stmt, UseTree};

use crate::Result;

use super::scope::{PathScope, PathScopeMatch};
use super::spec::{ForbidInventoryRule, LayerSpec};
#[cfg(any(feature = "ci-syntax", test))]
use super::syntax::{CfgTestCheck, ImplItemAttrs, ItemAttrs};
use super::walk::{RelativePath, WorkspaceWalker};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InventoryUsageCounts {
    pub submit: usize,
    pub collect: usize,
    pub iter: usize,
}

#[cfg(any(feature = "ci-syntax", test))]
impl From<(&BTreeSet<String>, TokenStream)> for InventoryUsageCounts {
    fn from((inventory_aliases, stream): (&BTreeSet<String>, TokenStream)) -> Self {
        let mut counts = Self::default();
        let mut stack = vec![stream];
        while let Some(current) = stack.pop() {
            let tokens: Vec<TokenTree> = current.into_iter().collect();
            let mut index = 0;
            while index < tokens.len() {
                if let TokenTree::Group(group) = &tokens[index] {
                    stack.push(group.stream());
                    index += 1;
                    continue;
                }
                if let Some(TokenTree::Ident(owner)) = tokens.get(index)
                    && inventory_aliases.contains(&owner.to_string())
                    && matches!(
                        tokens.get(index + 1),
                        Some(TokenTree::Punct(punct)) if punct.as_char() == ':'
                    )
                    && matches!(
                        tokens.get(index + 2),
                        Some(TokenTree::Punct(punct)) if punct.as_char() == ':'
                    )
                    && let Some(TokenTree::Ident(member)) = tokens.get(index + 3)
                {
                    let member_name = member.to_string();
                    if matches!(member_name.as_str(), "submit" | "collect")
                        && matches!(
                            tokens.get(index + 4),
                            Some(TokenTree::Punct(punct)) if punct.as_char() == '!'
                        )
                    {
                        if member_name == "submit" {
                            counts.submit += 1;
                        } else {
                            counts.collect += 1;
                        }
                        index += 5;
                        continue;
                    }
                    if member_name == "iter" {
                        counts.iter += 1;
                        index += 4;
                        continue;
                    }
                }
                index += 1;
            }
        }
        counts
    }
}

pub struct ForbidInventoryScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    rule: &'a ForbidInventoryRule,
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec, &'a ForbidInventoryRule)>
    for ForbidInventoryScanner<'a>
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, layers, rule): (&'a Path, &'a LayerSpec, &'a ForbidInventoryRule),
    ) -> Result<Self> {
        let scope = PathScope::try_from((
            layers,
            rule.crate_globs.as_slice(),
            rule.layers.as_slice(),
            rule.exclude_globs.as_slice(),
        ))?;
        Ok(Self { root, scope, rule })
    }
}

impl TryFrom<&ForbidInventoryScanner<'_>> for BTreeMap<String, usize> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(scanner: &ForbidInventoryScanner<'_>) -> Result<Self> {
        let mut counts = BTreeMap::new();
        if scanner.rule.check_manifests || !scanner.rule.check_sources {
            for path in Vec::<PathBuf>::from(WorkspaceWalker::Manifests(scanner.root)) {
                let rel = String::from(RelativePath(scanner.root, &path));
                if !bool::from(PathScopeMatch(&scanner.scope, &rel)) {
                    continue;
                }
                let Ok(content) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                    &path,
                    16 * 1024 * 1024,
                ) else {
                    continue;
                };
                if bool::from(ManifestInventoryChecker(&content)) {
                    counts.insert(rel, 1);
                }
            }
        }
        if scanner.rule.check_sources || !scanner.rule.check_manifests {
            #[cfg(any(feature = "ci-syntax", test))]
            {
                let sources = Vec::<PathBuf>::from(WorkspaceWalker::ProductionSources {
                    dir: scanner.root,
                    skip_build_rs: false,
                });
                for path in sources {
                    let rel = String::from(RelativePath(scanner.root, &path));
                    if !bool::from(PathScopeMatch(&scanner.scope, &rel)) {
                        continue;
                    }
                    let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                        &path,
                        16 * 1024 * 1024,
                    ) else {
                        continue;
                    };
                    let Ok(file) = syn::parse_file(&source) else {
                        continue;
                    };
                    let mut visitor = InventoryUsageVisitor::default();
                    visitor.visit_file(&file);
                    let usage = visitor.counts;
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
            }
            #[cfg(not(any(feature = "ci-syntax", test)))]
            {
                return Err(
                    "ForbidInventory source scanning requires the `ci-syntax` feature on `vmux_dx`"
                        .into(),
                );
            }
        }
        Ok(counts)
    }
}

struct ManifestInventoryChecker<'a>(&'a str);

impl From<ManifestInventoryChecker<'_>> for bool {
    fn from(ManifestInventoryChecker(content): ManifestInventoryChecker<'_>) -> Self {
        let Ok(table) = toml::from_str::<toml::Table>(content) else {
            return false;
        };
        let mut dep_tables = vec![&table];
        if let Some(workspace) = table.get("workspace").and_then(toml::Value::as_table) {
            dep_tables.push(workspace);
        }
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            dep_tables.extend(targets.values().filter_map(toml::Value::as_table));
        }
        for dep_table in dep_tables {
            for section_name in ["dependencies", "dev-dependencies", "build-dependencies"] {
                let Some(section) = dep_table.get(section_name).and_then(toml::Value::as_table)
                else {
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
impl Default for InventoryUsageVisitor {
    fn default() -> Self {
        Self {
            inventory_aliases: BTreeSet::from(["inventory".to_string()]),
            direct_submit_aliases: BTreeSet::new(),
            direct_collect_aliases: BTreeSet::new(),
            direct_iter_aliases: BTreeSet::new(),
            glob_imported_inventory: false,
            counts: InventoryUsageCounts::default(),
        }
    }
}

#[cfg(any(feature = "ci-syntax", test))]
impl<'ast> Visit<'ast> for InventoryUsageVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        let attrs: &[Attribute] = ItemAttrs(item).into();
        if bool::from(CfgTestCheck::TestOnly(attrs)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        if bool::from(CfgTestCheck::TestOnly(&func.attrs))
            || bool::from(CfgTestCheck::TestAttr(&func.attrs))
        {
            return;
        }
        visit::visit_item_fn(self, func);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs: &[Attribute] = ImplItemAttrs(item).into();
        if bool::from(CfgTestCheck::TestOnly(attrs)) || bool::from(CfgTestCheck::TestAttr(attrs)) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if bool::from(CfgTestCheck::TestOnly(&module.attrs)) {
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
        if bool::from(CfgTestCheck::TestOnly(&item.attrs)) {
            return;
        }
        let mut stack: Vec<(Vec<String>, &UseTree)> = vec![(Vec::new(), &item.tree)];
        while let Some((prefix, tree)) = stack.pop() {
            let is_local_prefix = matches!(
                prefix.first().map(String::as_str),
                Some("crate" | "super" | "self")
            );
            let is_inventory_parent = !is_local_prefix
                && prefix
                    .last()
                    .is_some_and(|segment| self.inventory_aliases.contains(segment));
            match tree {
                UseTree::Path(path) => {
                    let mut next = prefix;
                    next.push(path.ident.to_string());
                    stack.push((next, &path.tree));
                }
                UseTree::Name(name) => {
                    if is_inventory_parent {
                        let ident = name.ident.to_string();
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
                    if source == "inventory" && !is_local_prefix {
                        self.inventory_aliases.insert(local);
                    } else if is_inventory_parent {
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
                    if is_inventory_parent {
                        self.glob_imported_inventory = true;
                    }
                }
                UseTree::Group(group) => {
                    for child in group.items.iter().rev() {
                        stack.push((prefix.clone(), child));
                    }
                }
            }
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if let Stmt::Macro(stmt_macro) = stmt
            && bool::from(CfgTestCheck::TestOnly(&stmt_macro.attrs))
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
            let matches_parent = !matches!(
                rest.first().map(String::as_str),
                Some("crate" | "super" | "self")
            ) && rest
                .last()
                .is_some_and(|segment| self.inventory_aliases.contains(segment));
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
        let nested = InventoryUsageCounts::from((&self.inventory_aliases, mac.tokens.clone()));
        self.counts.submit += nested.submit;
        self.counts.collect += nested.collect;
        self.counts.iter += nested.iter;
    }

    fn visit_expr_path(&mut self, expr: &'ast ExprPath) {
        let segments: Vec<String> = expr
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        if let Some((last, rest)) = segments.split_last() {
            let matches_parent = !matches!(
                rest.first().map(String::as_str),
                Some("crate" | "super" | "self")
            ) && rest
                .last()
                .is_some_and(|segment| self.inventory_aliases.contains(segment));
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
