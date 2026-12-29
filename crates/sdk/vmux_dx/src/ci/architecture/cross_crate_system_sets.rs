use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use syn::visit::{self, Visit};
use syn::{
    ImplItemFn, Item, ItemConst, ItemEnum, ItemFn, ItemImpl, ItemMod, ItemStatic, ItemStruct,
    ItemTrait, ItemType, Path as SynPath, Stmt, UseTree, Visibility,
};

use crate::Result;

use super::scope::PathScopeMatch;
use super::spec::{CrossCrateSystemSetsRule, LayerSpec, PathScope};
use super::syntax::{CfgTestCheck, DeriveCheck};
use super::walk::{RelativePath, WorkspaceWalker};

pub struct CrossCrateSystemSetsScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    allow_target_crates: &'a [String],
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec, &'a CrossCrateSystemSetsRule)>
    for CrossCrateSystemSetsScanner<'a>
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, layers, rule): (&'a Path, &'a LayerSpec, &'a CrossCrateSystemSetsRule),
    ) -> Result<Self> {
        let scope = PathScope::try_from((
            layers,
            rule.crate_globs.as_slice(),
            rule.layers.as_slice(),
            rule.exclude_globs.as_slice(),
        ))?;
        Ok(Self {
            root,
            scope,
            allow_target_crates: &rule.allow_target_crates,
        })
    }
}

impl From<&CrossCrateSystemSetsScanner<'_>> for BTreeSet<String> {
    fn from(scanner: &CrossCrateSystemSetsScanner<'_>) -> Self {
        let target_crates = BTreeMap::<String, PathBuf>::from(scanner);
        let mut system_sets_by_crate = BTreeMap::new();
        for (crate_name, crate_dir) in &target_crates {
            if scanner
                .allow_target_crates
                .iter()
                .any(|allowed| allowed == crate_name)
            {
                continue;
            }
            let mut sets = BTreeSet::new();
            let sources = Vec::<PathBuf>::from(WorkspaceWalker::ProductionSources {
                dir: &crate_dir.join("src"),
                skip_build_rs: true,
            });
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
                SystemSetCollector { sets: &mut sets }.visit_file(&file);
            }
            system_sets_by_crate.insert(crate_name.clone(), sets);
        }
        let mut edges = BTreeSet::new();
        for (crate_name, crate_dir) in &target_crates {
            let sources = Vec::<PathBuf>::from(WorkspaceWalker::ProductionSources {
                dir: &crate_dir.join("src"),
                skip_build_rs: true,
            });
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
                let rel = String::from(RelativePath(scanner.root, &path));
                let mut analyzer = ModuleSystemSetAnalyzer {
                    rel_path: &rel,
                    source_crate: crate_name,
                    system_sets_by_crate: &system_sets_by_crate,
                    edges: &mut edges,
                };
                analyzer.extend([file.items.as_slice()]);
            }
        }
        edges
    }
}

impl From<&CrossCrateSystemSetsScanner<'_>> for BTreeMap<String, PathBuf> {
    fn from(scanner: &CrossCrateSystemSetsScanner<'_>) -> Self {
        let mut crates = BTreeMap::new();
        for manifest_path in Vec::<PathBuf>::from(WorkspaceWalker::Manifests(scanner.root)) {
            let Some(crate_dir) = manifest_path.parent() else {
                continue;
            };
            let rel_dir = String::from(RelativePath(scanner.root, crate_dir));
            let rel_manifest = String::from(RelativePath(scanner.root, &manifest_path));
            if !bool::from(PathScopeMatch(&scanner.scope, &rel_dir))
                && !bool::from(PathScopeMatch(&scanner.scope, &rel_manifest))
            {
                continue;
            }
            let Ok(source) = vmux_path::BoundedFile::read_following_symlinks_to_string(
                &manifest_path,
                16 * 1024 * 1024,
            ) else {
                continue;
            };
            let Ok(table) = toml::from_str::<toml::Table>(&source) else {
                continue;
            };
            let Some(crate_name) = table
                .get("package")
                .and_then(toml::Value::as_table)
                .and_then(|pkg| pkg.get("name"))
                .and_then(toml::Value::as_str)
                .map(str::to_string)
            else {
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

impl<'ast> Visit<'ast> for SystemSetCollector<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        match item {
            Item::Struct(item_struct)
                if !bool::from(CfgTestCheck::TestOnly(&item_struct.attrs))
                    && matches!(item_struct.vis, Visibility::Public(_))
                    && bool::from(DeriveCheck::Attrs(&item_struct.attrs, &["SystemSet"])) =>
            {
                self.sets.insert(item_struct.ident.to_string());
            }
            Item::Enum(item_enum)
                if !bool::from(CfgTestCheck::TestOnly(&item_enum.attrs))
                    && matches!(item_enum.vis, Visibility::Public(_))
                    && bool::from(DeriveCheck::Attrs(&item_enum.attrs, &["SystemSet"])) =>
            {
                self.sets.insert(item_enum.ident.to_string());
            }
            Item::Mod(module) if !bool::from(CfgTestCheck::TestOnly(&module.attrs)) => {
                if let Some((_, nested)) = &module.content {
                    for child in nested {
                        self.visit_item(child);
                    }
                }
            }
            _ => {}
        }
    }
}

struct ModuleSystemSetAnalyzer<'a> {
    rel_path: &'a str,
    source_crate: &'a str,
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    edges: &'a mut BTreeSet<String>,
}

impl<'ast> Extend<&'ast [Item]> for ModuleSystemSetAnalyzer<'_> {
    fn extend<T: IntoIterator<Item = &'ast [Item]>>(&mut self, iter: T) {
        let mut stack: Vec<&'ast [Item]> = iter.into_iter().collect();
        while let Some(items) = stack.pop() {
            let mut use_paths = Vec::new();
            let mut aliases = BTreeMap::new();
            for item in items {
                match item {
                    Item::Use(item_use) if !bool::from(CfgTestCheck::TestOnly(&item_use.attrs)) => {
                        let mut collector = UsePathCollector {
                            source_crate: self.source_crate,
                            system_sets_by_crate: self.system_sets_by_crate,
                            paths: &mut use_paths,
                            aliases: &mut aliases,
                        };
                        collector.extend([&item_use.tree]);
                    }
                    Item::ExternCrate(ext) if !bool::from(CfgTestCheck::TestOnly(&ext.attrs)) => {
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
            for path in &use_paths {
                if let Some((target_crate, set_name)) = Option::from(CrossCratePathMatcher {
                    source_crate: self.source_crate,
                    system_sets_by_crate: self.system_sets_by_crate,
                    aliases: &aliases,
                    segments: path,
                }) {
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
            for item in items.iter().rev() {
                if let Item::Mod(module) = item
                    && !bool::from(CfgTestCheck::TestOnly(&module.attrs))
                    && let Some((_, nested)) = &module.content
                {
                    stack.push(nested.as_slice());
                }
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

impl<'ast> Extend<&'ast UseTree> for UsePathCollector<'_> {
    fn extend<T: IntoIterator<Item = &'ast UseTree>>(&mut self, iter: T) {
        let mut stack: Vec<(Vec<String>, &'ast UseTree)> =
            iter.into_iter().map(|tree| (Vec::new(), tree)).collect();
        while let Some((prefix, tree)) = stack.pop() {
            let resolved = match tree {
                UseTree::Path(path) => {
                    let mut next = prefix;
                    next.push(path.ident.to_string());
                    stack.push((next, &path.tree));
                    None
                }
                UseTree::Name(name) => {
                    let ident = name.ident.to_string();
                    if ident == "self" {
                        (!prefix.is_empty()).then(|| {
                            let local = prefix.last().cloned();
                            (prefix, local)
                        })
                    } else {
                        let mut full = prefix;
                        full.push(ident.clone());
                        Some((full, Some(ident)))
                    }
                }
                UseTree::Rename(rename) => {
                    let orig = rename.ident.to_string();
                    let local = rename.rename.to_string();
                    let mut full = prefix;
                    if orig != "self" {
                        full.push(orig);
                    }
                    (!full.is_empty()).then_some((full, Some(local)))
                }
                UseTree::Group(group) => {
                    for item in group.items.iter().rev() {
                        stack.push((prefix.clone(), item));
                    }
                    None
                }
                UseTree::Glob(_) => (!prefix.is_empty()).then_some((prefix, None)),
            };
            if let Some((full, local_name)) = resolved {
                if let (Some(first), Some(local)) = (full.first(), local_name.as_deref())
                    && first != self.source_crate
                    && self.system_sets_by_crate.contains_key(first)
                    && full
                        .iter()
                        .all(|segment| !segment.starts_with(|ch: char| ch.is_ascii_uppercase()))
                    && local != "_"
                {
                    self.aliases.insert(local.to_string(), first.clone());
                }
                self.paths.push(full);
            }
        }
    }
}

struct CrossCratePathMatcher<'a> {
    source_crate: &'a str,
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    aliases: &'a BTreeMap<String, String>,
    segments: &'a [String],
}

impl<'a> From<CrossCratePathMatcher<'a>> for Option<(&'a str, &'a str)> {
    fn from(matcher: CrossCratePathMatcher<'a>) -> Self {
        if matcher.segments.len() < 2 {
            return None;
        }
        let first = matcher.segments[0].as_str();
        let target_crate = if matcher.system_sets_by_crate.contains_key(first) {
            first
        } else {
            matcher.aliases.get(first)?.as_str()
        };
        if target_crate == matcher.source_crate {
            return None;
        }
        let target_sets = matcher.system_sets_by_crate.get(target_crate)?;
        for segment in &matcher.segments[1..] {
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
        if !bool::from(CfgTestCheck::TestOnly(&module.attrs)) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        if !bool::from(CfgTestCheck::TestOnly(&func.attrs)) {
            visit::visit_item_fn(self, func);
        }
    }

    fn visit_impl_item_fn(&mut self, func: &'ast ImplItemFn) {
        if !bool::from(CfgTestCheck::TestOnly(&func.attrs)) {
            visit::visit_impl_item_fn(self, func);
        }
    }

    fn visit_item_impl(&mut self, block: &'ast ItemImpl) {
        if !bool::from(CfgTestCheck::TestOnly(&block.attrs)) {
            visit::visit_item_impl(self, block);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        if !bool::from(CfgTestCheck::TestOnly(&item.attrs)) {
            visit::visit_item_struct(self, item);
        }
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        if !bool::from(CfgTestCheck::TestOnly(&item.attrs)) {
            visit::visit_item_enum(self, item);
        }
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        if !bool::from(CfgTestCheck::TestOnly(&item.attrs)) {
            visit::visit_item_const(self, item);
        }
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        if !bool::from(CfgTestCheck::TestOnly(&item.attrs)) {
            visit::visit_item_static(self, item);
        }
    }

    fn visit_item_type(&mut self, item: &'ast ItemType) {
        if !bool::from(CfgTestCheck::TestOnly(&item.attrs)) {
            visit::visit_item_type(self, item);
        }
    }

    fn visit_item_trait(&mut self, item: &'ast ItemTrait) {
        if !bool::from(CfgTestCheck::TestOnly(&item.attrs)) {
            visit::visit_item_trait(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if let Stmt::Item(Item::Use(item_use)) = stmt {
            if !bool::from(CfgTestCheck::TestOnly(&item_use.attrs)) {
                let mut paths = Vec::new();
                let mut local_aliases = self.aliases.clone();
                let mut collector = UsePathCollector {
                    source_crate: self.source_crate,
                    system_sets_by_crate: self.system_sets_by_crate,
                    paths: &mut paths,
                    aliases: &mut local_aliases,
                };
                collector.extend([&item_use.tree]);
                for path in &paths {
                    if let Some((target_crate, set_name)) = Option::from(CrossCratePathMatcher {
                        source_crate: self.source_crate,
                        system_sets_by_crate: self.system_sets_by_crate,
                        aliases: &local_aliases,
                        segments: path,
                    }) {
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
            if let Some((target_crate, set_name)) = Option::from(CrossCratePathMatcher {
                source_crate: self.source_crate,
                system_sets_by_crate: self.system_sets_by_crate,
                aliases: self.aliases,
                segments: &segments,
            }) {
                self.edges
                    .insert(format!("{} -> {target_crate}::{set_name}", self.rel_path));
            }
        }
        visit::visit_path(self, path);
    }
}
