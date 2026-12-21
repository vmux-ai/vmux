use std::collections::BTreeSet;
use std::path::Path;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, ExprMethodCall, Item, ItemEnum, ItemImpl, ItemMod, ItemStruct, Meta, Token, Type,
};

use super::{Workspace, cfg_test, collect_paths, test_source, walk};

const STANDARD_GROUPS: &[&str] = &[
    "DefaultPlugins",
    "MinimalPlugins",
    "MobilePlugins",
    "ServerPlugins",
];

const CANONICAL_GROUPS_PATH: &str = "crates/sdk/vmux_sdk/src/groups.rs";

const FROZEN_VMUX_APP_DOMAIN_ITEMS: &[&str] = &[
    "crates/product/vmux_app/src/feature_flag_identity.rs::Component:Candidate",
    "crates/product/vmux_app/src/feature_flag_identity.rs::Component:Create",
    "crates/product/vmux_app/src/feature_flag_identity.rs::Component:Location",
    "crates/product/vmux_app/src/feature_flag_identity.rs::Component:Read",
    "crates/product/vmux_app/src/feature_flag_identity.rs::Component:Retried",
    "crates/product/vmux_app/src/feature_flag_identity.rs::system:created",
    "crates/product/vmux_app/src/feature_flag_identity.rs::system:read",
    "crates/product/vmux_app/src/feature_flag_identity.rs::system:start",
    "crates/product/vmux_app/src/feature_flags.rs::Component:FlagCache",
    "crates/product/vmux_app/src/feature_flags.rs::Resource:WriterRole",
    "crates/product/vmux_app/src/feature_flags.rs::system:bind_cache",
    "crates/product/vmux_app/src/feature_flags.rs::system:bind_credentials",
    "crates/product/vmux_app/src/feature_flags.rs::system:configure_release",
    "crates/product/vmux_app/src/feature_flags_admin.rs::system:configure_endpoints",
    "crates/product/vmux_app/src/host_runtime.rs::system:install_daemon_role",
    "crates/product/vmux_app/src/runtime.rs::system:sync_menu_wake",
];

#[test]
fn vmux_app_facade_does_not_grow_domain_declarations() {
    let root = Workspace::current().0;
    let src_dir = root.join("crates/product/vmux_app/src");
    let mut found = BTreeSet::new();

    walk(&src_dir, &mut |path, source| {
        if test_source(path) || in_bin_dir(path) {
            return;
        }
        let rel = relative_path(&root, path);
        let file = syn::parse_file(source).expect("parse vmux_app source");
        for entry in collect_domain_items(&file) {
            found.insert(format!("{rel}::{entry}"));
        }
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
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();

    walk(&crates_dir, &mut |path, source| {
        if test_source(path) {
            return;
        }
        let rel = relative_path(&root, path);
        if rel == CANONICAL_GROUPS_PATH || rel.starts_with("crates/sdk/vmux_dx/lints/ui/") {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        for item in collect_standard_group_definitions(&file) {
            violations.push(format!("{rel}: {item}"));
        }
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

fn in_bin_dir(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "bin")
}

fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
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
