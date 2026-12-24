use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, File, ImplItemFn, Item, ItemConst, ItemEnum, ItemFn, ItemImpl, ItemMod, ItemStatic,
    ItemStruct, ItemTrait, ItemType, Meta, Path as SynPath, Stmt, Token, UseTree, Visibility,
};

use super::Workspace;

const BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/system_set_boundaries.baseline";

#[test]
fn cross_feature_system_sets_do_not_exceed_baseline() {
    let root = Workspace::current().0;
    let current = collect_workspace_cross_feature_edges(&root);
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_source = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_source);
    let added = evaluate_subset_ratchet(&current, &baseline);
    assert!(
        added.is_empty(),
        "new cross-feature SystemSet reference(s) detected (VMX-961); schedule via Bevy semantic schedules or vmux_ecs core pipeline SystemSets instead of importing sibling feature SystemSets:\n{}",
        added.join("\n")
    );
}

#[test]
fn system_set_boundaries_baseline_does_not_grow_beyond_merge_base() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_source = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current_baseline = parse_baseline(&current_source);
    assert!(
        current_baseline.is_empty(),
        "{BASELINE_REL_PATH} is permanently locked at 0 entries (VMX-995)"
    );
    let Some(base_baseline) = load_base_baseline(&root) else {
        return;
    };
    let added = evaluate_subset_ratchet(&current_baseline, &base_baseline);
    assert!(
        added.is_empty(),
        "do not add entries to {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
        added.join("\n")
    );
}

#[test]
fn system_set_boundaries_rejects_new_cross_feature_import_and_qualified_path() {
    let mut sets_by_crate = BTreeMap::new();
    sets_by_crate.insert(
        "vmux_layout".to_string(),
        collect_public_system_sets_from_source(
            r#"
            #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub struct LayoutUiProjectionSet;

            #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub enum NativePresentationSet {
                Sync,
                Present,
            }
            "#,
        ),
    );
    sets_by_crate.insert(
        "vmux_browser".to_string(),
        collect_public_system_sets_from_source(
            r#"
            #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub struct BrowserLoadSet;
            "#,
        ),
    );

    let import_file = syn::parse_file(
        r#"
        use vmux_layout::LayoutUiProjectionSet;

        fn register(app: &mut App) {
            app.add_systems(Update, sync.after(LayoutUiProjectionSet));
        }
        "#,
    )
    .unwrap();
    let import_edges = collect_cross_feature_edges_in_file(
        "crates/product/vmux_browser/src/new_feature.rs",
        "vmux_browser",
        &import_file,
        &sets_by_crate,
    );
    let empty_baseline = BTreeSet::new();
    assert_eq!(
        evaluate_subset_ratchet(&import_edges, &empty_baseline),
        vec![
            "crates/product/vmux_browser/src/new_feature.rs -> vmux_layout::LayoutUiProjectionSet"
                .to_string()
        ]
    );

    let qualified_file = syn::parse_file(
        r#"
        use vmux_layout::host as layout_host;

        fn register(app: &mut App) {
            app.add_systems(Update, sync.after(vmux_layout::NativePresentationSet::Sync));
            app.add_systems(Update, draw.before(layout_host::LayoutUiProjectionSet));
        }
        "#,
    )
    .unwrap();
    let qualified_edges = collect_cross_feature_edges_in_file(
        "crates/product/vmux_browser/src/present.rs",
        "vmux_browser",
        &qualified_file,
        &sets_by_crate,
    );
    assert_eq!(
        evaluate_subset_ratchet(&qualified_edges, &empty_baseline),
        vec![
            "crates/product/vmux_browser/src/present.rs -> vmux_layout::LayoutUiProjectionSet"
                .to_string(),
            "crates/product/vmux_browser/src/present.rs -> vmux_layout::NativePresentationSet"
                .to_string(),
        ]
    );

    let renamed_file = syn::parse_file(
        r#"
        use vmux_layout::host::LayoutUiProjectionSet as Projection;
        "#,
    )
    .unwrap();
    let renamed_edges = collect_cross_feature_edges_in_file(
        "crates/product/vmux_browser/src/alias.rs",
        "vmux_browser",
        &renamed_file,
        &sets_by_crate,
    );
    assert_eq!(
        evaluate_subset_ratchet(&renamed_edges, &empty_baseline),
        vec![
            "crates/product/vmux_browser/src/alias.rs -> vmux_layout::LayoutUiProjectionSet"
                .to_string()
        ]
    );
}

#[test]
fn system_set_boundaries_allows_core_ecs_and_internal_system_sets() {
    let mut sets_by_crate = BTreeMap::new();
    sets_by_crate.insert(
        "vmux_layout".to_string(),
        collect_public_system_sets_from_source(
            r#"
            #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub struct Ready;

            #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
            struct PrivatePhaseSet;
            "#,
        ),
    );
    sets_by_crate.insert(
        "vmux_browser".to_string(),
        collect_public_system_sets_from_source(
            r#"
            #[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub struct BrowserLoadSet;
            "#,
        ),
    );

    let allowed_file = syn::parse_file(
        r#"
        use crate::BrowserLoadSet;
        use vmux_ecs::CorePipelineSet;
        use vmux_ecs::watch::FileWatchSet;

        fn register(app: &mut App) {
            app.add_systems(
                Update,
                sync.in_set(CorePipelineSet::Domain)
                    .after(FileWatchSet::Receive)
                    .after(BrowserLoadSet)
                    .before(vmux_browser::BrowserLoadSet),
            );
            let _ = vmux_layout::Status::Ready;
            let _ = vmux_layout::PrivatePhaseSet;
        }

        #[cfg(test)]
        mod tests {
            use vmux_layout::Ready;

            fn test_only(app: &mut App) {
                app.add_systems(Update, check.after(Ready));
            }
        }
        "#,
    )
    .unwrap();
    let edges = collect_cross_feature_edges_in_file(
        "crates/product/vmux_browser/src/ok.rs",
        "vmux_browser",
        &allowed_file,
        &sets_by_crate,
    );
    assert!(edges.is_empty(), "unexpected edges: {edges:?}");
}

#[test]
fn system_set_boundaries_ratchet_is_shrink_only_and_blocks_baseline_growth() {
    let baseline = parse_baseline(
        "crates/product/vmux_browser/src/a.rs -> vmux_layout::SetA\n\
         crates/product/vmux_browser/src/b.rs -> vmux_layout::SetB\n",
    );

    let shrunk: BTreeSet<String> =
        ["crates/product/vmux_browser/src/a.rs -> vmux_layout::SetA".to_string()]
            .into_iter()
            .collect();
    assert!(evaluate_subset_ratchet(&shrunk, &baseline).is_empty());

    let grown: BTreeSet<String> = [
        "crates/product/vmux_browser/src/a.rs -> vmux_layout::SetA".to_string(),
        "crates/product/vmux_browser/src/b.rs -> vmux_layout::SetB".to_string(),
        "crates/product/vmux_browser/src/c.rs -> vmux_layout::SetC".to_string(),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        evaluate_subset_ratchet(&grown, &baseline),
        vec!["crates/product/vmux_browser/src/c.rs -> vmux_layout::SetC".to_string()]
    );
}

fn collect_workspace_cross_feature_edges(root: &Path) -> BTreeSet<String> {
    let crates = collect_target_crates(root);
    let mut system_sets_by_crate = BTreeMap::new();
    for (crate_name, crate_dir) in &crates {
        let mut sets = BTreeSet::new();
        walk_production_sources(&crate_dir.join("src"), &mut |_, source| {
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            collect_public_system_sets(&file.items, &mut sets);
        });
        system_sets_by_crate.insert(crate_name.clone(), sets);
    }

    let mut edges = BTreeSet::new();
    for (crate_name, crate_dir) in &crates {
        walk_production_sources(&crate_dir.join("src"), &mut |path, source| {
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            let rel = path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            edges.extend(collect_cross_feature_edges_in_file(
                &rel,
                crate_name,
                &file,
                &system_sets_by_crate,
            ));
        });
    }
    edges
}

fn collect_target_crates(root: &Path) -> BTreeMap<String, PathBuf> {
    let mut crates = BTreeMap::new();
    let feature_root = root.join("crates/product/feature");
    if let Ok(entries) = fs::read_dir(&feature_root) {
        for entry in entries.flatten() {
            let crate_dir = entry.path();
            if crate_dir.is_dir()
                && crate_dir.join("Cargo.toml").is_file()
                && let Some(name) = read_crate_name(&crate_dir)
            {
                crates.insert(name, crate_dir);
            }
        }
    }
    let browser_dir = root.join("crates/product/vmux_browser");
    if browser_dir.is_dir()
        && browser_dir.join("Cargo.toml").is_file()
        && let Some(name) = read_crate_name(&browser_dir)
    {
        crates.insert(name, browser_dir);
    }
    crates
}

fn read_crate_name(crate_dir: &Path) -> Option<String> {
    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).ok()?;
    let table = toml::from_str::<toml::Table>(&manifest).ok()?;
    let name = table
        .get("package")
        .and_then(toml::Value::as_table)
        .and_then(|pkg| pkg.get("name"))
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    name.or_else(|| {
        crate_dir
            .file_name()
            .and_then(|value| value.to_str())
            .map(str::to_string)
    })
}

fn walk_production_sources(dir: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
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
            if matches!(name, "target" | "tests" | "benches" | "examples" | "lints") {
                continue;
            }
            walk_production_sources(&path, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        if let Ok(source) = fs::read_to_string(&path) {
            visit_file(&path, &source);
        }
    }
}

fn collect_public_system_sets_from_source(source: &str) -> BTreeSet<String> {
    let file = syn::parse_file(source).expect("parse fixture source");
    let mut sets = BTreeSet::new();
    collect_public_system_sets(&file.items, &mut sets);
    sets
}

fn collect_public_system_sets(items: &[Item], sets: &mut BTreeSet<String>) {
    for item in items {
        match item {
            Item::Struct(item_struct)
                if !is_cfg_test(&item_struct.attrs)
                    && matches!(item_struct.vis, Visibility::Public(_))
                    && derives_system_set(&item_struct.attrs) =>
            {
                sets.insert(item_struct.ident.to_string());
            }
            Item::Enum(item_enum)
                if !is_cfg_test(&item_enum.attrs)
                    && matches!(item_enum.vis, Visibility::Public(_))
                    && derives_system_set(&item_enum.attrs) =>
            {
                sets.insert(item_enum.ident.to_string());
            }
            Item::Mod(module) if !is_cfg_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_public_system_sets(nested, sets);
                }
            }
            _ => {}
        }
    }
}

fn derives_system_set(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| meta_derives_system_set(&attr.meta))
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
        if cfg_requires_test(condition) {
            return false;
        }
        return items.iter().skip(1).any(meta_derives_system_set);
    }
    false
}

fn collect_cross_feature_edges_in_file(
    rel_path: &str,
    source_crate: &str,
    file: &File,
    system_sets_by_crate: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut edges = BTreeSet::new();
    audit_module_items(
        rel_path,
        source_crate,
        &file.items,
        system_sets_by_crate,
        &mut edges,
    );
    edges
}

fn audit_module_items(
    rel_path: &str,
    source_crate: &str,
    items: &[Item],
    system_sets_by_crate: &BTreeMap<String, BTreeSet<String>>,
    edges: &mut BTreeSet<String>,
) {
    let mut use_paths = Vec::new();
    let mut aliases = BTreeMap::new();

    for item in items {
        match item {
            Item::Use(item_use) if !is_cfg_test(&item_use.attrs) => {
                let mut prefix = Vec::new();
                collect_use_tree(
                    &mut prefix,
                    &item_use.tree,
                    &mut use_paths,
                    &mut aliases,
                    source_crate,
                    system_sets_by_crate,
                );
            }
            Item::ExternCrate(ext) if !is_cfg_test(&ext.attrs) => {
                let target = ext.ident.to_string();
                if target != source_crate
                    && system_sets_by_crate.contains_key(&target)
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
        if let Some((target_crate, set_name)) =
            match_cross_feature_path(source_crate, path, system_sets_by_crate, &aliases)
        {
            edges.insert(format!("{rel_path} -> {target_crate}::{set_name}"));
        }
    }

    let mut visitor = CrossFeaturePathVisitor {
        rel_path,
        source_crate,
        system_sets_by_crate,
        aliases: &aliases,
        edges,
    };
    for item in items {
        if matches!(item, Item::Use(_) | Item::Mod(_)) {
            continue;
        }
        visitor.visit_item(item);
    }

    for item in items {
        let Item::Mod(module) = item else {
            continue;
        };
        if is_cfg_test(&module.attrs) {
            continue;
        }
        if let Some((_, nested)) = &module.content {
            audit_module_items(rel_path, source_crate, nested, system_sets_by_crate, edges);
        }
    }
}

fn collect_use_tree(
    prefix: &mut Vec<String>,
    tree: &UseTree,
    paths: &mut Vec<Vec<String>>,
    aliases: &mut BTreeMap<String, String>,
    source_crate: &str,
    system_sets_by_crate: &BTreeMap<String, BTreeSet<String>>,
) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            collect_use_tree(
                prefix,
                &path.tree,
                paths,
                aliases,
                source_crate,
                system_sets_by_crate,
            );
            prefix.pop();
        }
        UseTree::Name(name) => {
            let ident = name.ident.to_string();
            if ident == "self" {
                if !prefix.is_empty() {
                    record_module_alias(
                        prefix,
                        prefix.last().map(String::as_str),
                        aliases,
                        source_crate,
                        system_sets_by_crate,
                    );
                    paths.push(prefix.clone());
                }
                return;
            }
            let mut full = prefix.clone();
            full.push(ident.clone());
            record_module_alias(
                &full,
                Some(ident.as_str()),
                aliases,
                source_crate,
                system_sets_by_crate,
            );
            paths.push(full);
        }
        UseTree::Rename(rename) => {
            let orig = rename.ident.to_string();
            let local = rename.rename.to_string();
            let mut full = prefix.clone();
            if orig != "self" {
                full.push(orig);
            }
            if !full.is_empty() {
                record_module_alias(
                    &full,
                    Some(local.as_str()),
                    aliases,
                    source_crate,
                    system_sets_by_crate,
                );
                paths.push(full);
            }
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_use_tree(
                    prefix,
                    item,
                    paths,
                    aliases,
                    source_crate,
                    system_sets_by_crate,
                );
            }
        }
        UseTree::Glob(_) => {
            if !prefix.is_empty() {
                paths.push(prefix.clone());
            }
        }
    }
}

fn record_module_alias(
    full_path: &[String],
    local_name: Option<&str>,
    aliases: &mut BTreeMap<String, String>,
    source_crate: &str,
    system_sets_by_crate: &BTreeMap<String, BTreeSet<String>>,
) {
    let Some(first) = full_path.first() else {
        return;
    };
    let Some(local) = local_name else {
        return;
    };
    if first == source_crate || !system_sets_by_crate.contains_key(first) {
        return;
    }
    let all_lowercase = full_path
        .iter()
        .all(|segment| !segment.starts_with(|ch: char| ch.is_ascii_uppercase()));
    if all_lowercase && local != "_" {
        aliases.insert(local.to_string(), first.clone());
    }
}

fn match_cross_feature_path<'a>(
    source_crate: &str,
    segments: &'a [String],
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    aliases: &'a BTreeMap<String, String>,
) -> Option<(&'a str, &'a str)> {
    if segments.len() < 2 {
        return None;
    }
    let first = segments[0].as_str();
    let target_crate = if system_sets_by_crate.contains_key(first) {
        first
    } else {
        aliases.get(first)?.as_str()
    };
    if target_crate == source_crate {
        return None;
    }
    let target_sets = system_sets_by_crate.get(target_crate)?;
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

struct CrossFeaturePathVisitor<'a> {
    rel_path: &'a str,
    source_crate: &'a str,
    system_sets_by_crate: &'a BTreeMap<String, BTreeSet<String>>,
    aliases: &'a BTreeMap<String, String>,
    edges: &'a mut BTreeSet<String>,
}

impl<'ast> Visit<'ast> for CrossFeaturePathVisitor<'_> {
    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if !is_cfg_test(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        if !is_cfg_test(&func.attrs) {
            visit::visit_item_fn(self, func);
        }
    }

    fn visit_impl_item_fn(&mut self, func: &'ast ImplItemFn) {
        if !is_cfg_test(&func.attrs) {
            visit::visit_impl_item_fn(self, func);
        }
    }

    fn visit_item_impl(&mut self, block: &'ast ItemImpl) {
        if !is_cfg_test(&block.attrs) {
            visit::visit_item_impl(self, block);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        if !is_cfg_test(&item.attrs) {
            visit::visit_item_struct(self, item);
        }
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        if !is_cfg_test(&item.attrs) {
            visit::visit_item_enum(self, item);
        }
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        if !is_cfg_test(&item.attrs) {
            visit::visit_item_const(self, item);
        }
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        if !is_cfg_test(&item.attrs) {
            visit::visit_item_static(self, item);
        }
    }

    fn visit_item_type(&mut self, item: &'ast ItemType) {
        if !is_cfg_test(&item.attrs) {
            visit::visit_item_type(self, item);
        }
    }

    fn visit_item_trait(&mut self, item: &'ast ItemTrait) {
        if !is_cfg_test(&item.attrs) {
            visit::visit_item_trait(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if let Stmt::Item(Item::Use(item_use)) = stmt {
            if !is_cfg_test(&item_use.attrs) {
                let mut prefix = Vec::new();
                let mut paths = Vec::new();
                let mut local_aliases = self.aliases.clone();
                collect_use_tree(
                    &mut prefix,
                    &item_use.tree,
                    &mut paths,
                    &mut local_aliases,
                    self.source_crate,
                    self.system_sets_by_crate,
                );
                for path in &paths {
                    if let Some((target_crate, set_name)) = match_cross_feature_path(
                        self.source_crate,
                        path,
                        self.system_sets_by_crate,
                        &local_aliases,
                    ) {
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
            if let Some((target_crate, set_name)) = match_cross_feature_path(
                self.source_crate,
                &segments,
                self.system_sets_by_crate,
                self.aliases,
            ) {
                self.edges
                    .insert(format!("{} -> {target_crate}::{set_name}", self.rel_path));
            }
        }
        visit::visit_path(self, path);
    }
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

fn parse_baseline(content: &str) -> BTreeSet<String> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

fn evaluate_subset_ratchet(current: &BTreeSet<String>, baseline: &BTreeSet<String>) -> Vec<String> {
    current.difference(baseline).cloned().collect()
}

fn load_base_baseline(root: &Path) -> Option<BTreeSet<String>> {
    let base_ref = Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"));
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{BASELINE_REL_PATH}")])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let content = String::from_utf8(output.stdout).ok()?;
    Some(parse_baseline(&content))
}
