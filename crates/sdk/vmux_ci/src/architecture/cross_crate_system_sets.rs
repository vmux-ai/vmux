use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, ImplItemFn, Item, ItemConst, ItemEnum, ItemFn, ItemImpl, ItemMod, ItemStatic,
    ItemStruct, ItemTrait, ItemType, Meta, Path as SynPath, Stmt, Token, UseTree, Visibility,
};

use crate::Result;

use super::spec::{CrossCrateSystemSetsRule, LayerSpec, PathScope};
use super::syntax::CfgTestCheck;
use super::walk::WorkspaceWalker;

pub struct CrossCrateSystemSetsScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    allow_target_crates: &'a [String],
}

impl<'a> CrossCrateSystemSetsScanner<'a> {
    pub fn new(
        root: &'a Path,
        layers: &'a LayerSpec,
        rule: &'a CrossCrateSystemSetsRule,
    ) -> Result<Self> {
        let scope = PathScope::new(layers, &rule.crate_globs, &rule.layers, &rule.exclude_globs)?;
        Ok(Self {
            root,
            scope,
            allow_target_crates: &rule.allow_target_crates,
        })
    }

    pub fn scan(&self) -> BTreeSet<String> {
        let target_crates = self.collect_target_crates();
        let mut system_sets_by_crate = BTreeMap::new();
        for (crate_name, crate_dir) in &target_crates {
            if self
                .allow_target_crates
                .iter()
                .any(|allowed| allowed == crate_name)
            {
                continue;
            }
            let mut sets = BTreeSet::new();
            let sources = WorkspaceWalker::new(self.root)
                .collect_production_sources(&crate_dir.join("src"), true);
            for path in sources {
                let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                    &path,
                    16 * 1024 * 1024,
                ) else {
                    continue;
                };
                let Ok(file) = syn::parse_file(&source) else {
                    continue;
                };
                SystemSetCollector { sets: &mut sets }.collect_items(&file.items);
            }
            system_sets_by_crate.insert(crate_name.clone(), sets);
        }
        let mut edges = BTreeSet::new();
        for (crate_name, crate_dir) in &target_crates {
            let sources = WorkspaceWalker::new(self.root)
                .collect_production_sources(&crate_dir.join("src"), true);
            for path in sources {
                let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                    &path,
                    16 * 1024 * 1024,
                ) else {
                    continue;
                };
                let Ok(file) = syn::parse_file(&source) else {
                    continue;
                };
                let rel = WorkspaceWalker::new(self.root).rel_path(&path);
                let mut analyzer = ModuleSystemSetAnalyzer {
                    rel_path: &rel,
                    source_crate: crate_name,
                    system_sets_by_crate: &system_sets_by_crate,
                    edges: &mut edges,
                };
                analyzer.audit_items(&file.items);
            }
        }
        edges
    }

    fn collect_target_crates(&self) -> BTreeMap<String, PathBuf> {
        let manifests = WorkspaceWalker::new(self.root).collect_manifests();
        let mut crates = BTreeMap::new();
        for manifest_path in manifests {
            let Some(crate_dir) = manifest_path.parent() else {
                continue;
            };
            let rel_dir = WorkspaceWalker::new(self.root).rel_path(crate_dir);
            let rel_manifest = WorkspaceWalker::new(self.root).rel_path(&manifest_path);
            if !self.scope.matches(&rel_dir) && !self.scope.matches(&rel_manifest) {
                continue;
            }
            let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                &manifest_path,
                16 * 1024 * 1024,
            ) else {
                continue;
            };
            let Some(crate_name) = WorkspaceWalker::read_crate_name(&source) else {
                continue;
            };
            crates.insert(crate_name, crate_dir.to_path_buf());
        }
        crates
    }
}

struct SystemSetCollector<'a> {
    sets: &'a mut BTreeSet<String>,
}

impl SystemSetCollector<'_> {
    fn collect_items(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Struct(item_struct)
                    if !CfgTestCheck(&item_struct.attrs).is_test_only()
                        && matches!(item_struct.vis, Visibility::Public(_))
                        && Self::derives_system_set(&item_struct.attrs) =>
                {
                    self.sets.insert(item_struct.ident.to_string());
                }
                Item::Enum(item_enum)
                    if !CfgTestCheck(&item_enum.attrs).is_test_only()
                        && matches!(item_enum.vis, Visibility::Public(_))
                        && Self::derives_system_set(&item_enum.attrs) =>
                {
                    self.sets.insert(item_enum.ident.to_string());
                }
                Item::Mod(module) if !CfgTestCheck(&module.attrs).is_test_only() => {
                    if let Some((_, nested)) = &module.content {
                        self.collect_items(nested);
                    }
                }
                _ => {}
            }
        }
    }

    fn derives_system_set(attrs: &[Attribute]) -> bool {
        attrs
            .iter()
            .any(|attr| Self::meta_derives_system_set(&attr.meta))
    }

    fn meta_derives_system_set(meta: &Meta) -> bool {
        let Meta::List(list) = meta else {
            return false;
        };
        if list.path.is_ident("derive") {
            let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
            let Ok(paths) = parser.parse2(list.tokens.clone()) else {
                return false;
            };
            return paths.iter().any(|path| {
                path.segments
                    .last()
                    .is_some_and(|segment| segment.ident == "SystemSet")
            });
        }
        if list.path.is_ident("cfg_attr") {
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let Ok(items) = parser.parse2(list.tokens.clone()) else {
                return false;
            };
            let Some(condition) = items.first() else {
                return false;
            };
            if CfgTestCheck::meta_requires_test(condition) {
                return false;
            }
            return items.iter().skip(1).any(Self::meta_derives_system_set);
        }
        false
    }
}

struct ModuleSystemSetAnalyzer<'a> {
    rel_path: &'a str,
    source_crate: &'a str,
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    edges: &'a mut BTreeSet<String>,
}

impl ModuleSystemSetAnalyzer<'_> {
    fn audit_items(&mut self, items: &[Item]) {
        let mut use_paths = Vec::new();
        let mut aliases = BTreeMap::new();
        for item in items {
            match item {
                Item::Use(item_use) if !CfgTestCheck(&item_use.attrs).is_test_only() => {
                    let mut collector = UsePathCollector {
                        source_crate: self.source_crate,
                        system_sets_by_crate: self.system_sets_by_crate,
                        paths: &mut use_paths,
                        aliases: &mut aliases,
                    };
                    let mut prefix = Vec::new();
                    collector.collect(&mut prefix, &item_use.tree);
                }
                Item::ExternCrate(ext) if !CfgTestCheck(&ext.attrs).is_test_only() => {
                    let target = ext.ident.to_string();
                    if target != self.source_crate
                        && self.system_sets_by_crate.contains_key(&target)
                        && let Some((_, rename)) = &ext.rename
                    {
                        let local = rename.to_string();
                        if local != "_" {
                            aliases.insert(local, target);
                        }
                    }
                }
                _ => {}
            }
        }
        let matcher = CrossCratePathMatcher {
            source_crate: self.source_crate,
            system_sets_by_crate: self.system_sets_by_crate,
            aliases: &aliases,
        };
        for path in &use_paths {
            if let Some((target_crate, set_name)) = matcher.match_path(path) {
                self.edges
                    .insert(format!("{} -> {target_crate}::{set_name}", self.rel_path));
            }
        }
        let mut visitor = CrossCratePathVisitor {
            rel_path: self.rel_path,
            source_crate: self.source_crate,
            system_sets_by_crate: self.system_sets_by_crate,
            aliases: &aliases,
            edges: self.edges,
        };
        for item in items {
            if !matches!(item, Item::Use(_) | Item::Mod(_)) {
                visitor.visit_item(item);
            }
        }
        for item in items {
            if let Item::Mod(module) = item
                && !CfgTestCheck(&module.attrs).is_test_only()
                && let Some((_, nested)) = &module.content
            {
                self.audit_items(nested);
            }
        }
    }
}

struct UsePathCollector<'a> {
    source_crate: &'a str,
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    paths: &'a mut Vec<Vec<String>>,
    aliases: &'a mut BTreeMap<String, String>,
}

impl UsePathCollector<'_> {
    fn collect(&mut self, prefix: &mut Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.collect(prefix, &path.tree);
                prefix.pop();
            }
            UseTree::Name(name) => {
                let ident = name.ident.to_string();
                if ident == "self" {
                    if !prefix.is_empty() {
                        self.record_module_alias(prefix, prefix.last().map(String::as_str));
                        self.paths.push(prefix.clone());
                    }
                    return;
                }
                let mut full = prefix.clone();
                full.push(ident.clone());
                self.record_module_alias(&full, Some(ident.as_str()));
                self.paths.push(full);
            }
            UseTree::Rename(rename) => {
                let orig = rename.ident.to_string();
                let local = rename.rename.to_string();
                let mut full = prefix.clone();
                if orig != "self" {
                    full.push(orig);
                }
                if !full.is_empty() {
                    self.record_module_alias(&full, Some(local.as_str()));
                    self.paths.push(full);
                }
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.collect(prefix, item);
                }
            }
            UseTree::Glob(_) => {
                if !prefix.is_empty() {
                    self.paths.push(prefix.clone());
                }
            }
        }
    }

    fn record_module_alias(&mut self, full_path: &[String], local_name: Option<&str>) {
        let Some(first) = full_path.first() else {
            return;
        };
        let Some(local) = local_name else {
            return;
        };
        if first == self.source_crate || !self.system_sets_by_crate.contains_key(first) {
            return;
        }
        let all_lowercase = full_path
            .iter()
            .all(|segment| !segment.starts_with(|ch: char| ch.is_ascii_uppercase()));
        if all_lowercase && local != "_" {
            self.aliases.insert(local.to_string(), first.clone());
        }
    }
}

struct CrossCratePathMatcher<'a> {
    source_crate: &'a str,
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    aliases: &'a BTreeMap<String, String>,
}

impl<'a> CrossCratePathMatcher<'a> {
    fn match_path(&self, segments: &'a [String]) -> Option<(&'a str, &'a str)> {
        if segments.len() < 2 {
            return None;
        }
        let first = segments[0].as_str();
        let target_crate = if self.system_sets_by_crate.contains_key(first) {
            first
        } else {
            self.aliases.get(first)?.as_str()
        };
        if target_crate == self.source_crate {
            return None;
        }
        let target_sets = self.system_sets_by_crate.get(target_crate)?;
        for segment in &segments[1..] {
            if target_sets.contains(segment.as_str()) {
                return Some((target_crate, segment.as_str()));
            }
            if segment.starts_with(|ch: char| ch.is_ascii_uppercase()) {
                return None;
            }
        }
        None
    }
}

struct CrossCratePathVisitor<'a> {
    rel_path: &'a str,
    source_crate: &'a str,
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    aliases: &'a BTreeMap<String, String>,
    edges: &'a mut BTreeSet<String>,
}

impl<'ast> Visit<'ast> for CrossCratePathVisitor<'_> {
    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if !CfgTestCheck(&module.attrs).is_test_only() {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        if !CfgTestCheck(&func.attrs).is_test_only() {
            visit::visit_item_fn(self, func);
        }
    }

    fn visit_impl_item_fn(&mut self, func: &'ast ImplItemFn) {
        if !CfgTestCheck(&func.attrs).is_test_only() {
            visit::visit_impl_item_fn(self, func);
        }
    }

    fn visit_item_impl(&mut self, block: &'ast ItemImpl) {
        if !CfgTestCheck(&block.attrs).is_test_only() {
            visit::visit_item_impl(self, block);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        if !CfgTestCheck(&item.attrs).is_test_only() {
            visit::visit_item_struct(self, item);
        }
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        if !CfgTestCheck(&item.attrs).is_test_only() {
            visit::visit_item_enum(self, item);
        }
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        if !CfgTestCheck(&item.attrs).is_test_only() {
            visit::visit_item_const(self, item);
        }
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        if !CfgTestCheck(&item.attrs).is_test_only() {
            visit::visit_item_static(self, item);
        }
    }

    fn visit_item_type(&mut self, item: &'ast ItemType) {
        if !CfgTestCheck(&item.attrs).is_test_only() {
            visit::visit_item_type(self, item);
        }
    }

    fn visit_item_trait(&mut self, item: &'ast ItemTrait) {
        if !CfgTestCheck(&item.attrs).is_test_only() {
            visit::visit_item_trait(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if let Stmt::Item(Item::Use(item_use)) = stmt {
            if !CfgTestCheck(&item_use.attrs).is_test_only() {
                let mut prefix = Vec::new();
                let mut paths = Vec::new();
                let mut local_aliases = self.aliases.clone();
                let mut collector = UsePathCollector {
                    source_crate: self.source_crate,
                    system_sets_by_crate: self.system_sets_by_crate,
                    paths: &mut paths,
                    aliases: &mut local_aliases,
                };
                collector.collect(&mut prefix, &item_use.tree);
                let matcher = CrossCratePathMatcher {
                    source_crate: self.source_crate,
                    system_sets_by_crate: self.system_sets_by_crate,
                    aliases: &local_aliases,
                };
                for path in &paths {
                    if let Some((target_crate, set_name)) = matcher.match_path(path) {
                        self.edges
                            .insert(format!("{} -> {target_crate}::{set_name}", self.rel_path));
                    }
                }
            }
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_path(&mut self, path: &'ast SynPath) {
        if path.segments.len() >= 2 {
            let segments: Vec<String> = path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            let matcher = CrossCratePathMatcher {
                source_crate: self.source_crate,
                system_sets_by_crate: self.system_sets_by_crate,
                aliases: self.aliases,
            };
            if let Some((target_crate, set_name)) = matcher.match_path(&segments) {
                self.edges
                    .insert(format!("{} -> {target_crate}::{set_name}", self.rel_path));
            }
        }
        visit::visit_path(self, path);
    }
}
