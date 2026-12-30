use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprMethodCall, ImplItem, Item, ItemEnum, ItemImpl, ItemMod, ItemStruct, Meta,
    Token, Type,
};

use super::support::workspace_index;
use super::{Workspace, cfg_test, collect_paths, test_source};

const STANDARD_GROUPS: &[&str] = &[
    "DefaultPlugins",
    "MinimalPlugins",
    "MobilePlugins",
    "ServerPlugins",
];

const CANONICAL_GROUPS_PATH: &str = "crates/sdk/vmux_sdk/src/groups.rs";

const FROZEN_VMUX_APP_DOMAIN_ITEMS: &[&str] = &[];

#[test]
fn vmux_app_facade_does_not_grow_domain_declarations() {
    let found = workspace_index().with_parsed_files(|workspace| {
        let mut found = BTreeSet::new();
        for entry in workspace.crates_walk_files() {
            if !entry
                .meta
                .rel_path
                .starts_with("crates/product/vmux_app/src/")
                || test_source(&entry.meta.abs_path)
                || in_bin_dir(&entry.meta.abs_path)
            {
                continue;
            }
            let file = entry.parsed.expect("parse vmux_app source");
            for item in collect_domain_items(file) {
                found.insert(format!("{}::{item}", entry.meta.rel_path));
            }
        }
        found
    });

    let allowlist: BTreeSet<String> = FROZEN_VMUX_APP_DOMAIN_ITEMS
        .iter()
        .map(|entry| (*entry).to_string())
        .collect();
    let unexpected: Vec<_> = found.difference(&allowlist).cloned().collect();
    let stale: Vec<_> = allowlist.difference(&found).cloned().collect();

    assert!(
        unexpected.is_empty(),
        "crates/product/vmux_app/src must remain a pure composition facade (no new Component, Resource, or domain systems):\n{}",
        unexpected.join("\n")
    );
    assert!(
        stale.is_empty(),
        "retire resolved legacy entries from FROZEN_VMUX_APP_DOMAIN_ITEMS:\n{}",
        stale.join("\n")
    );
}

#[test]
fn standard_plugin_groups_are_defined_only_in_vmux_sdk() {
    let violations = workspace_index().with_parsed_files(|workspace| {
        let mut violations = Vec::new();
        for entry in workspace.crates_walk_files() {
            if test_source(&entry.meta.abs_path)
                || entry.meta.rel_path == CANONICAL_GROUPS_PATH
                || entry
                    .meta
                    .rel_path
                    .starts_with("crates/sdk/vmux_dx/lints/ui/")
            {
                continue;
            }
            if let Ok(file) = entry.parsed {
                for item in collect_standard_group_definitions(file) {
                    violations.push(format!("{}: {item}", entry.meta.rel_path));
                }
            }
        }
        violations
    });

    assert!(
        violations.is_empty(),
        "MinimalPlugins/DefaultPlugins/MobilePlugins/ServerPlugins must be defined only in {CANONICAL_GROUPS_PATH} (re-export from vmux_sdk instead):\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_app_facade_audit_catches_new_components_resources_and_systems() {
    let sample = syn::parse_file(
        r#"
        #[derive(Component)]
        struct LeakedMarker;

        #[derive(Resource, Default)]
        struct LeakedState;

        struct BadPlugin;
        impl Plugin for BadPlugin {
            fn build(&self, app: &mut App) {
                app.add_systems(Update, (step_one, step_two).chain())
                    .add_observer(on_changed);
            }
        }

        #[cfg(test)]
        mod tests {
            #[derive(Component)]
            struct TestOnly;
            fn setup(app: &mut App) {
                app.add_systems(Update, test_step);
            }
        }
    "#,
    )
    .unwrap();

    assert_eq!(
        collect_domain_items(&sample),
        BTreeSet::from([
            "Component:LeakedMarker".to_string(),
            "Resource:LeakedState".to_string(),
            "system:on_changed".to_string(),
            "system:step_one".to_string(),
            "system:step_two".to_string(),
        ])
    );
}

#[test]
fn standard_plugin_group_audit_catches_duplicates_and_allows_reexports() {
    let duplicate = syn::parse_file(
        r#"
        pub struct DefaultPlugins;
        impl PluginGroup for DefaultPlugins {
            fn build(self) -> PluginGroupBuilder {
                PluginGroupBuilder::start::<Self>()
            }
        }
    "#,
    )
    .unwrap();
    assert_eq!(
        collect_standard_group_definitions(&duplicate),
        vec![
            "struct DefaultPlugins".to_string(),
            "impl PluginGroup for DefaultPlugins".to_string(),
        ]
    );

    let reexport = syn::parse_file(
        r#"
        pub use vmux_sdk::DefaultPlugins;
        pub use vmux_sdk::MinimalPlugins;
        pub use vmux_sdk::ServerPlugins;
    "#,
    )
    .unwrap();
    assert!(collect_standard_group_definitions(&reexport).is_empty());
}

#[test]
fn no_duplicate_vmux_plugin_declarations_across_vmux_app_and_vmux_desktop() {
    let (product_app_declarations, app_declarations) =
        workspace_index().with_parsed_files(|workspace| {
            let mut product_app_declarations = Vec::new();
            let mut app_declarations = Vec::new();
            for entry in workspace.crates_walk_files() {
                if test_source(&entry.meta.abs_path) {
                    continue;
                }
                let Ok(file) = entry.parsed else {
                    continue;
                };
                let rel = &entry.meta.rel_path;
                if rel.starts_with("crates/product/app/") && rel.contains("/src/") {
                    for item in collect_named_type_declarations(file, "VmuxPlugin") {
                        product_app_declarations.push(format!("{rel}: {item}"));
                    }
                } else if rel.starts_with("crates/product/vmux_app/src/") {
                    for item in collect_named_type_declarations(file, "VmuxPlugin") {
                        app_declarations.push(format!("{rel}: {item}"));
                    }
                }
            }
            (product_app_declarations, app_declarations)
        });

    assert!(
        product_app_declarations.is_empty(),
        "crates/product/app/* crates must use app-specific root plugin names (e.g. VmuxDesktopPlugin) rather than VmuxPlugin:\n{}",
        product_app_declarations.join("\n")
    );
    let total_files: BTreeSet<&str> = product_app_declarations
        .iter()
        .chain(app_declarations.iter())
        .filter_map(|entry| entry.split_once(':').map(|(file, _)| file))
        .collect();
    assert!(
        total_files.len() <= 1,
        "VmuxPlugin must not be declared in multiple crates across vmux_app and crates/product/app/*:\n{}",
        product_app_declarations
            .iter()
            .chain(app_declarations.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn desktop_app_plugins_registers_at_most_one_entry_plugin_per_product_feature_crate() {
    let root = Workspace::current().0;
    let feature_crates = discover_product_feature_crates(&root);
    assert!(
        !feature_crates.is_empty(),
        "expected product plugin crates under crates/product"
    );
    let plugin_path = root.join("crates/product/vmux_app/src/plugin.rs");
    let source = fs::read_to_string(&plugin_path).expect("read vmux_app/src/plugin.rs");
    let file = syn::parse_file(&source).expect("parse vmux_app/src/plugin.rs");
    let mut violations =
        audit_plugin_group_feature_entries(&file, "DesktopAppPlugins", &feature_crates, true);
    for (group_name, require_crate_root) in [
        ("MobileAppPlugins", true),
        ("CliAppPlugins", true),
        ("DaemonAppPlugins", false),
    ] {
        violations.extend(audit_plugin_group_feature_entries(
            &file,
            group_name,
            &feature_crates,
            require_crate_root,
        ));
    }
    for rel in [
        "crates/product/app/vmux_desktop/src/lib.rs",
        "crates/product/app/vmux_desktop/src/plugin.rs",
        "crates/product/app/vmux_cli/src/main.rs",
        "crates/product/app/vmux_cli/src/plugin.rs",
    ] {
        let app_source = fs::read_to_string(root.join(rel))
            .unwrap_or_else(|error| panic!("read {rel}: {error}"));
        let app_file =
            syn::parse_file(&app_source).unwrap_or_else(|error| panic!("parse {rel}: {error}"));
        for direct in collect_direct_app_feature_registrations(&app_file, &feature_crates) {
            violations.push(format!(
                "{rel}: product app bootstrap must compose product feature crates via `vmux_app`, found `{direct}`"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "product app plugin groups and entry points must register at most one entry plugin per product feature crate:\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_plugin_collision_and_feature_entry_audits_catch_violations() {
    let collision = syn::parse_file(
        r#"
        pub struct VmuxPlugin;
        impl Plugin for VmuxPlugin {
            fn build(&self, _app: &mut App) {}
        }
    "#,
    )
    .unwrap();
    assert_eq!(
        collect_named_type_declarations(&collision, "VmuxPlugin"),
        vec![
            "struct VmuxPlugin".to_string(),
            "impl Plugin for VmuxPlugin".to_string(),
        ]
    );

    let sample = syn::parse_file(
        r#"
        impl PluginGroup for DesktopAppPlugins {
            fn build(self) -> PluginGroupBuilder {
                PluginGroupBuilder::start::<Self>()
                    .add(vmux_account::AccountPlugin::default())
                    .add(vmux_account::local::LocalPlugin)
                    .add(vmux_service::plugin::ServicePlugin)
                    .add(vmux_setting::SettingPlugin)
            }
        }
    "#,
    )
    .unwrap();
    let features = BTreeSet::from([
        "vmux_account".to_string(),
        "vmux_service".to_string(),
        "vmux_setting".to_string(),
    ]);
    let violations =
        audit_plugin_group_feature_entries(&sample, "DesktopAppPlugins", &features, true);
    assert_eq!(violations.len(), 3, "violations: {violations:?}");
    assert!(
        violations
            .iter()
            .any(|entry| entry.contains("vmux_account") && entry.contains("multiple"))
    );
    assert!(
        violations
            .iter()
            .any(|entry| entry.contains("vmux_account::local::LocalPlugin"))
    );
    assert!(
        violations
            .iter()
            .any(|entry| entry.contains("vmux_service::plugin::ServicePlugin"))
    );

    let direct_app = syn::parse_file(
        r#"
        impl Plugin for VmuxDesktopPlugin {
            fn build(&self, app: &mut App) {
                app.add_plugins((vmux_app::DesktopAppPlugins, vmux_account::AccountPlugin::default()));
            }
        }
        #[cfg(test)]
        mod tests {
            fn check(app: &mut App) {
                app.add_plugins(vmux_setting::SettingPlugin);
            }
        }
    "#,
    )
    .unwrap();
    assert_eq!(
        collect_direct_app_feature_registrations(&direct_app, &features),
        vec!["vmux_account::AccountPlugin".to_string()]
    );
}

fn in_bin_dir(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "bin")
}

fn collect_domain_items(file: &syn::File) -> BTreeSet<String> {
    let mut visitor = DomainItemAudit::default();
    visitor.visit_file(file);
    visitor.items
}

#[derive(Default)]
struct DomainItemAudit {
    items: BTreeSet<String>,
}

impl DomainItemAudit {
    fn record_derives(&mut self, attrs: &[Attribute], ident: &syn::Ident) {
        for kind in derived_ecs_kinds(attrs) {
            self.items.insert(format!("{kind}:{ident}"));
        }
    }
}

impl<'ast> Visit<'ast> for DomainItemAudit {
    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if !cfg_test(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        if cfg_test(&item.attrs) {
            return;
        }
        self.record_derives(&item.attrs, &item.ident);
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        if cfg_test(&item.attrs) {
            return;
        }
        self.record_derives(&item.attrs, &item.ident);
    }

    fn visit_item_fn(&mut self, func: &'ast syn::ItemFn) {
        if !cfg_test(&func.attrs) {
            visit::visit_item_fn(self, func);
        }
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        if !cfg_test(&item.attrs) {
            visit::visit_item_impl(self, item);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        let mut systems = BTreeSet::new();
        match call.method.to_string().as_str() {
            "add_systems" => {
                if let Some(expr) = call.args.iter().nth(1) {
                    collect_paths(expr, &mut systems);
                }
            }
            "add_observer" => {
                if let Some(expr) = call.args.first() {
                    collect_paths(expr, &mut systems);
                }
            }
            _ => {}
        }
        for system in systems {
            self.items.insert(format!("system:{system}"));
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn derived_ecs_kinds(attrs: &[Attribute]) -> BTreeSet<&'static str> {
    let mut kinds = BTreeSet::new();
    for attr in attrs {
        collect_derive_meta(&attr.meta, &mut kinds);
    }
    kinds
}

fn collect_derive_meta(meta: &Meta, kinds: &mut BTreeSet<&'static str>) {
    let Meta::List(list) = meta else {
        return;
    };
    if list.path.is_ident("derive") {
        let parser = Punctuated::<syn::Path, Token![,]>::parse_terminated;
        if let Ok(paths) = parser.parse2(list.tokens.clone()) {
            for path in paths {
                if let Some(segment) = path.segments.last() {
                    match segment.ident.to_string().as_str() {
                        "Component" => {
                            kinds.insert("Component");
                        }
                        "Resource" => {
                            kinds.insert("Resource");
                        }
                        _ => {}
                    }
                }
            }
        }
        return;
    }
    if list.path.is_ident("cfg_attr") {
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        if let Ok(items) = parser.parse2(list.tokens.clone()) {
            for nested in items.iter().skip(1) {
                collect_derive_meta(nested, kinds);
            }
        }
    }
}

fn collect_standard_group_definitions(file: &syn::File) -> Vec<String> {
    let mut found = Vec::new();
    collect_group_items(&file.items, &mut found);
    found
}

fn collect_group_items(items: &[Item], found: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Struct(item) if !cfg_test(&item.attrs) => {
                let name = item.ident.to_string();
                if STANDARD_GROUPS.contains(&name.as_str()) {
                    found.push(format!("struct {name}"));
                }
            }
            Item::Enum(item) if !cfg_test(&item.attrs) => {
                let name = item.ident.to_string();
                if STANDARD_GROUPS.contains(&name.as_str()) {
                    found.push(format!("enum {name}"));
                }
            }
            Item::Impl(item) if !cfg_test(&item.attrs) => {
                let Some((_, trait_path, _)) = &item.trait_ else {
                    continue;
                };
                if trait_path
                    .segments
                    .last()
                    .is_none_or(|segment| segment.ident != "PluginGroup")
                {
                    continue;
                }
                let Type::Path(self_ty) = item.self_ty.as_ref() else {
                    continue;
                };
                if let Some(segment) = self_ty.path.segments.last() {
                    let name = segment.ident.to_string();
                    if STANDARD_GROUPS.contains(&name.as_str()) {
                        found.push(format!("impl PluginGroup for {name}"));
                    }
                }
            }
            Item::Mod(module) if !cfg_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_group_items(nested, found);
                }
            }
            _ => {}
        }
    }
}

fn collect_named_type_declarations(file: &syn::File, target: &str) -> Vec<String> {
    let mut found = Vec::new();
    collect_named_type_items(&file.items, target, &mut found);
    found
}

fn collect_named_type_items(items: &[Item], target: &str, found: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Struct(item) if !cfg_test(&item.attrs) && item.ident == target => {
                found.push(format!("struct {target}"));
            }
            Item::Enum(item) if !cfg_test(&item.attrs) && item.ident == target => {
                found.push(format!("enum {target}"));
            }
            Item::Impl(item) if !cfg_test(&item.attrs) => {
                let Type::Path(self_ty) = item.self_ty.as_ref() else {
                    continue;
                };
                if self_ty
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == target)
                {
                    let trait_name = item
                        .trait_
                        .as_ref()
                        .and_then(|(_, path, _)| path.segments.last())
                        .map(|segment| format!("{} for ", segment.ident))
                        .unwrap_or_default();
                    found.push(format!("impl {trait_name}{target}"));
                }
            }
            Item::Mod(module) if !cfg_test(&module.attrs) => {
                if let Some((_, nested)) = &module.content {
                    collect_named_type_items(nested, target, found);
                }
            }
            _ => {}
        }
    }
}

fn discover_product_feature_crates(root: &Path) -> BTreeSet<String> {
    let mut crates = BTreeSet::new();
    let Ok(entries) = fs::read_dir(root.join("crates/product")) else {
        return crates;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && path.join("Cargo.toml").is_file()
            && let Some(name) = path.file_name().and_then(|name| name.to_str())
            && !matches!(name, "vmux_app" | "vmux_contract")
        {
            crates.insert(name.to_string());
        }
    }
    crates
}

fn audit_plugin_group_feature_entries(
    file: &syn::File,
    group_name: &str,
    feature_crates: &BTreeSet<String>,
    require_crate_root: bool,
) -> Vec<String> {
    let mut visitor = DesktopFeatureEntryAudit::default();
    for item in &file.items {
        let Item::Impl(item) = item else {
            continue;
        };
        if cfg_test(&item.attrs) {
            continue;
        }
        let Some((_, trait_path, _)) = &item.trait_ else {
            continue;
        };
        if trait_path
            .segments
            .last()
            .is_none_or(|segment| segment.ident != "PluginGroup")
        {
            continue;
        }
        let Type::Path(self_ty) = item.self_ty.as_ref() else {
            continue;
        };
        if self_ty
            .path
            .segments
            .last()
            .is_none_or(|segment| segment.ident != group_name)
        {
            continue;
        }
        for member in &item.items {
            if let ImplItem::Fn(method) = member
                && method.sig.ident == "build"
            {
                visitor.visit_block(&method.block);
            }
        }
    }

    let mut per_crate: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut violations = Vec::new();
    for segments in visitor.added_paths {
        let Some(crate_name) = segments.first() else {
            continue;
        };
        if !feature_crates.contains(crate_name) {
            continue;
        }
        let rendered = segments.join("::");
        if require_crate_root && segments.len() != 2 {
            violations.push(format!(
                "{group_name}: product feature crate `{crate_name}` must be registered via a crate-root entry plugin, found `{rendered}`"
            ));
        }
        per_crate
            .entry(crate_name.clone())
            .or_default()
            .push(rendered);
    }
    for (crate_name, entries) in per_crate {
        if entries.len() > 1 {
            violations.push(format!(
                "{group_name}: product feature crate `{crate_name}` registered multiple entry plugins: {}",
                entries.join(", ")
            ));
        }
    }
    violations
}

fn collect_direct_app_feature_registrations(
    file: &syn::File,
    feature_crates: &BTreeSet<String>,
) -> Vec<String> {
    let mut visitor = DirectAppFeatureAudit::default();
    visitor.visit_file(file);
    let mut found = Vec::new();
    for segments in visitor.added_paths {
        if let Some(crate_name) = segments.first()
            && feature_crates.contains(crate_name)
        {
            found.push(segments.join("::"));
        }
    }
    found
}

#[derive(Default)]
struct DirectAppFeatureAudit {
    added_paths: Vec<Vec<String>>,
}

impl<'ast> Visit<'ast> for DirectAppFeatureAudit {
    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if !cfg_test(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, func: &'ast syn::ItemFn) {
        if !cfg_test(&func.attrs) {
            visit::visit_item_fn(self, func);
        }
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        if !cfg_test(&item.attrs) {
            visit::visit_item_impl(self, item);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if (call.method == "add" || call.method == "add_plugins")
            && let Some(arg) = call.args.first()
        {
            collect_plugin_expr_paths(arg, &mut self.added_paths);
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn collect_plugin_expr_paths(expr: &Expr, out: &mut Vec<Vec<String>>) {
    match expr {
        Expr::Tuple(tuple) => {
            for elem in &tuple.elems {
                collect_plugin_expr_paths(elem, out);
            }
        }
        Expr::Group(group) => collect_plugin_expr_paths(&group.expr, out),
        Expr::Paren(paren) => collect_plugin_expr_paths(&paren.expr, out),
        other => {
            if let Some(path) = extract_plugin_type_path(other) {
                out.push(path);
            }
        }
    }
}

#[derive(Default)]
struct DesktopFeatureEntryAudit {
    added_paths: Vec<Vec<String>>,
}

impl<'ast> Visit<'ast> for DesktopFeatureEntryAudit {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == "add"
            && let Some(arg) = call.args.first()
            && let Some(path) = extract_plugin_type_path(arg)
        {
            self.added_paths.push(path);
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn extract_plugin_type_path(expr: &Expr) -> Option<Vec<String>> {
    match expr {
        Expr::Path(path) => Some(
            path.path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect(),
        ),
        Expr::Struct(expr_struct) => Some(
            expr_struct
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect(),
        ),
        Expr::Call(call) => {
            let Expr::Path(func_path) = call.func.as_ref() else {
                return None;
            };
            let mut segments: Vec<String> = func_path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            if segments.len() >= 3
                && segments
                    .last()
                    .is_some_and(|s| s == "default" || s == "new")
            {
                segments.pop();
            }
            Some(segments)
        }
        Expr::Group(group) => extract_plugin_type_path(&group.expr),
        Expr::Paren(paren) => extract_plugin_type_path(&paren.expr),
        _ => None,
    }
}
