use std::collections::{BTreeMap, BTreeSet};

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, File, ImplItemFn, Item, ItemConst, ItemEnum, ItemFn, ItemImpl, ItemMod, ItemStatic,
    ItemStruct, ItemTrait, ItemType, Meta, Path as SynPath, Stmt, Token, UseTree, Visibility,
};

use super::support::ast::{cfg_requires_test, is_test_only_cfg};
use super::support::workspace_index;

#[test]
fn cross_feature_system_sets_do_not_exceed_baseline() {
    let violations: Vec<String> = collect_workspace_cross_feature_edges()
        .into_iter()
        .collect();
    assert!(
        violations.is_empty(),
        "cross-feature SystemSet reference(s) detected (VMX-961); schedule via Bevy semantic schedules or vmux_ecs core pipeline SystemSets instead of importing sibling feature SystemSets:\n{}",
        violations.join("\n")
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
    assert_eq!(
        import_edges,
        BTreeSet::from([
            "crates/product/vmux_browser/src/new_feature.rs -> vmux_layout::LayoutUiProjectionSet"
                .to_string()
        ])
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
        qualified_edges,
        BTreeSet::from([
            "crates/product/vmux_browser/src/present.rs -> vmux_layout::LayoutUiProjectionSet"
                .to_string(),
            "crates/product/vmux_browser/src/present.rs -> vmux_layout::NativePresentationSet"
                .to_string(),
        ])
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
        renamed_edges,
        BTreeSet::from([
            "crates/product/vmux_browser/src/alias.rs -> vmux_layout::LayoutUiProjectionSet"
                .to_string()
        ])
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

fn collect_workspace_cross_feature_edges() -> BTreeSet<String> {
    let target_crates = collect_target_crates();
    workspace_index().with_parsed_files(move |workspace| {
        let mut system_sets_by_crate: BTreeMap<String, BTreeSet<String>> = target_crates
            .values()
            .map(|name| (name.clone(), BTreeSet::new()))
            .collect();
        for (meta, file) in workspace.production_files() {
            if let Some(crate_name) = target_crates.get(&meta.crate_root)
                && meta.rel_path.contains("/src/")
                && let Some(sets) = system_sets_by_crate.get_mut(crate_name)
            {
                collect_public_system_sets(&file.items, sets);
            }
        }

        let mut edges = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if let Some(crate_name) = target_crates.get(&meta.crate_root)
                && meta.rel_path.contains("/src/")
            {
                edges.extend(collect_cross_feature_edges_in_file(
                    &meta.rel_path,
                    crate_name,
                    file,
                    &system_sets_by_crate,
                ));
            }
        }
        edges
    })
}

fn collect_target_crates() -> BTreeMap<String, String> {
    let mut crates = BTreeMap::new();
    for manifest in workspace_index().manifests() {
        let is_feature = manifest
            .crate_root
            .strip_prefix("crates/product/feature/")
            .is_some_and(|rest| !rest.contains('/'));
        let is_browser = manifest.crate_root == "crates/product/vmux_browser";
        if !is_feature && !is_browser {
            continue;
        }
        let name = manifest.package_name.clone().unwrap_or_else(|| {
            manifest
                .crate_root
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_string()
        });
        crates.insert(manifest.crate_root.clone(), name);
    }
    crates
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
                if !is_test_only_cfg(&item_struct.attrs)
                    && matches!(item_struct.vis, Visibility::Public(_))
                    && derives_system_set(&item_struct.attrs) =>
            {
                sets.insert(item_struct.ident.to_string());
            }
            Item::Enum(item_enum)
                if !is_test_only_cfg(&item_enum.attrs)
                    && matches!(item_enum.vis, Visibility::Public(_))
                    && derives_system_set(&item_enum.attrs) =>
            {
                sets.insert(item_enum.ident.to_string());
            }
            Item::Mod(module) if !is_test_only_cfg(&module.attrs) => {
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
            Item::Use(item_use) if !is_test_only_cfg(&item_use.attrs) => {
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
            Item::ExternCrate(ext) if !is_test_only_cfg(&ext.attrs) => {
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
        if is_test_only_cfg(&module.attrs) {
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
        if !is_test_only_cfg(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, func: &'ast ItemFn) {
        if !is_test_only_cfg(&func.attrs) {
            visit::visit_item_fn(self, func);
        }
    }

    fn visit_impl_item_fn(&mut self, func: &'ast ImplItemFn) {
        if !is_test_only_cfg(&func.attrs) {
            visit::visit_impl_item_fn(self, func);
        }
    }

    fn visit_item_impl(&mut self, block: &'ast ItemImpl) {
        if !is_test_only_cfg(&block.attrs) {
            visit::visit_item_impl(self, block);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        if !is_test_only_cfg(&item.attrs) {
            visit::visit_item_struct(self, item);
        }
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        if !is_test_only_cfg(&item.attrs) {
            visit::visit_item_enum(self, item);
        }
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        if !is_test_only_cfg(&item.attrs) {
            visit::visit_item_const(self, item);
        }
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        if !is_test_only_cfg(&item.attrs) {
            visit::visit_item_static(self, item);
        }
    }

    fn visit_item_type(&mut self, item: &'ast ItemType) {
        if !is_test_only_cfg(&item.attrs) {
            visit::visit_item_type(self, item);
        }
    }

    fn visit_item_trait(&mut self, item: &'ast ItemTrait) {
        if !is_test_only_cfg(&item.attrs) {
            visit::visit_item_trait(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if let Stmt::Item(Item::Use(item_use)) = stmt {
            if !is_test_only_cfg(&item_use.attrs) {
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
