use std::collections::BTreeSet;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Fields, File, ImplItem, Item, ItemEnum, ItemMod, ItemStruct, Meta, Path as SynPath,
    Token, TraitItem, Type,
};

use super::support::ast::{
    cfg_requires_test, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs,
    trait_item_attrs,
};
use super::support::workspace_index;

const RULE_REGISTRY: &str = "resource_registry";
const RULE_MANAGER: &str = "resource_manager";
const RULE_POOL: &str = "resource_pool";
const RULE_STORE: &str = "resource_store";
const RULE_HANDLE: &str = "resource_handle";
const RULE_CONFIG: &str = "resource_config";
const RULE_APP_STATE: &str = "resource_app_state";

const FORBIDDEN_RESOURCE_SUFFIXES: &[(&str, &str)] = &[
    ("Registry", RULE_REGISTRY),
    ("Manager", RULE_MANAGER),
    ("Pool", RULE_POOL),
    ("Store", RULE_STORE),
    ("Handle", RULE_HANDLE),
];

const CONFIG_RESOURCE_SUFFIXES: &[&str] = &[
    "Config",
    "Configuration",
    "Defaults",
    "Options",
    "Overrides",
    "Policy",
    "Prefs",
    "Scheme",
    "Schemes",
    "Settings",
];

const ALLOWLIST_EXACT_NAMES: &[&str] = &["DiagnosticsConfig", "PowerState"];

const ALLOWLIST_PREFIXES: &[&str] = &["Bridge", "EventLoop", "Next", "Shutdown", "Signal", "Time"];

const ALLOWLIST_SUFFIXES: &[&str] = &[
    "Backend",
    "Bridge",
    "Cache",
    "Channel",
    "Clock",
    "Counter",
    "Dispatchers",
    "DryRun",
    "EnvAnchor",
    "EnvConfig",
    "Environment",
    "Epoch",
    "Generation",
    "Index",
    "Mock",
    "Permissions",
    "Proxy",
    "Receiver",
    "Recorder",
    "Revision",
    "Runtime",
    "Sender",
    "Seq",
    "Sequence",
    "Wake",
];

#[test]
fn ecs_resource_discipline_does_not_regress() {
    let violations: Vec<String> = workspace_index()
        .with_parsed_files(|workspace| {
            let mut entries = BTreeSet::new();
            for (meta, file) in workspace.production_files() {
                entries.extend(collect_file_resource_violations(&meta.rel_path, file));
            }
            entries
        })
        .into_iter()
        .collect();

    assert!(
        violations.is_empty(),
        "#[derive(Resource)] is restricted to (1) process-singleton OS/runtime/channel/wake/test handles, (2) derived O(1) indexes/caches/permissions/dispatchers & monotonic sequence counters, and (3) immutable startup *EnvConfig snapshots & zero-sized registration guards; model app state, UI state, and settings/configs as Entities + Components:\n{}",
        violations.join("\n")
    );
}

#[test]
fn resource_discipline_enforces_strict_allowlist_and_ignores_non_resource_or_test_types() {
    let source = r#"
        #[derive(Resource)]
        struct FooSettings {
            a: u32,
        }

        #[derive(Resource)]
        struct OpenDropdown(Option<Entity>);

        #[derive(Resource)]
        struct FooRegistry(HashMap<String, Entity>);

        #[derive(bevy_ecs::prelude::Resource, Clone)]
        struct SessionManager(u32);

        #[derive(bevy::prelude::Resource)]
        enum WorkerPool {
            Idle,
            Busy,
        }

        #[cfg_attr(feature = "ecs", derive(Resource))]
        struct SecretStore {
            path: String,
        }

        #[derive(Resource)]
        struct SocketHandle(u32);

        #[derive(Resource)]
        struct PrimitivesInstalled;

        #[derive(Resource)]
        struct RegisteredJob<J>(PhantomData<fn() -> J>);

        #[derive(Resource)]
        struct RegisteredMulti<A, B> {
            a: std::marker::PhantomData<fn() -> A>,
            b: core::marker::PhantomData<fn() -> B>,
        }

        #[derive(Resource)]
        struct FooEnvConfig {
            url: String,
        }

        #[derive(Resource)]
        struct ProcessEnvironment(String);

        #[derive(Resource)]
        struct DiagnosticsConfig {
            max_files: usize,
        }

        #[derive(Resource)]
        struct TokioRuntime(Handle);

        #[derive(Resource)]
        struct IdentityIndex(HashMap<String, Entity>);

        #[derive(Resource)]
        struct CaptureSequence(u64);

        #[derive(Resource)]
        struct Time;

        #[derive(Resource)]
        struct PowerState {
            battery: Option<u8>,
        }

        #[derive(Resource)]
        struct NextPruneAt(i64);

        #[derive(Component)]
        struct DbHandle;

        #[derive(Component)]
        struct RouteRegistry;

        #[derive(Message)]
        struct PoolStore;

        struct PlainSettings {
            a: u32,
        }

        #[cfg(test)]
        #[derive(Resource)]
        struct TestOnlySettings {
            a: u32,
        }

        #[cfg_attr(test, derive(Resource))]
        struct TestDeriveState(bool);

        #[cfg(test)]
        mod tests {
            #[derive(Resource)]
            struct InTestModStore(u32);
        }

        #[test]
        fn unit_test() {
            #[derive(Resource)]
            struct InTestFnPool(u32);
        }
    "#;
    let file = syn::parse_file(source).expect("parse resource fixture");
    let found = collect_file_resource_violations("crates/sdk/vmux_sample/src/lib.rs", &file);
    assert_eq!(
        found,
        BTreeSet::from([
            "crates/sdk/vmux_sample/src/lib.rs::FooRegistry|resource_registry".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::FooSettings|resource_config".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::OpenDropdown|resource_app_state".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::SecretStore|resource_store".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::SessionManager|resource_manager".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::SocketHandle|resource_handle".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::WorkerPool|resource_pool".to_string(),
        ])
    );

    let test_only_file =
        syn::parse_file("#![cfg(test)]\n#[derive(Resource)]\nstruct FileTestState(u32);\n")
            .expect("parse test-only file");
    assert!(
        collect_file_resource_violations("crates/sdk/vmux_sample/src/lib.rs", &test_only_file)
            .is_empty()
    );
}

fn collect_file_resource_violations(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut visitor = ResourceDisciplineVisitor {
        rel_path,
        mod_stack: Vec::new(),
        entries: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.entries
}

struct ResourceDisciplineVisitor<'a> {
    rel_path: &'a str,
    mod_stack: Vec<String>,
    entries: BTreeSet<String>,
}

impl ResourceDisciplineVisitor<'_> {
    fn record_if_disallowed(
        &mut self,
        attrs: &[Attribute],
        ident: &syn::Ident,
        is_zst_marker: bool,
    ) {
        if !derives_resource(attrs) {
            return;
        }
        let name = ident.to_string();
        if let Some(rule) = classify_resource(&name, is_zst_marker) {
            self.entries
                .insert(format_entry(self.rel_path, &self.mod_stack, &name, rule));
        }
    }
}

impl<'ast> Visit<'ast> for ResourceDisciplineVisitor<'_> {
    fn visit_file(&mut self, file: &'ast File) {
        if !is_test_only_cfg(&file.attrs) {
            visit::visit_file(self, file);
        }
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if !is_test_only_cfg(attrs) && !has_test_attr(attrs) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
            return;
        }
        if module.content.is_some() {
            self.mod_stack.push(module.ident.to_string());
            visit::visit_item_mod(self, module);
            self.mod_stack.pop();
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        self.record_if_disallowed(&item.attrs, &item.ident, is_zero_sized_marker(&item.fields));
        visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        self.record_if_disallowed(&item.attrs, &item.ident, false);
        visit::visit_item_enum(self, item);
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
}

fn classify_resource(name: &str, is_zst_marker: bool) -> Option<&'static str> {
    for &(suffix, rule) in FORBIDDEN_RESOURCE_SUFFIXES {
        if name.ends_with(suffix) {
            return Some(rule);
        }
    }
    if is_allowlisted_resource(name, is_zst_marker) {
        return None;
    }
    if CONFIG_RESOURCE_SUFFIXES
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        return Some(RULE_CONFIG);
    }
    Some(RULE_APP_STATE)
}

fn is_allowlisted_resource(name: &str, is_zst_marker: bool) -> bool {
    is_zst_marker
        || ALLOWLIST_EXACT_NAMES.contains(&name)
        || ALLOWLIST_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
        || ALLOWLIST_SUFFIXES
            .iter()
            .any(|suffix| name.ends_with(suffix))
}

fn is_zero_sized_marker(fields: &Fields) -> bool {
    match fields {
        Fields::Unit => true,
        Fields::Unnamed(unnamed) => unnamed
            .unnamed
            .iter()
            .all(|field| is_phantom_data(&field.ty)),
        Fields::Named(named) => named.named.iter().all(|field| is_phantom_data(&field.ty)),
    }
}

fn is_phantom_data(ty: &Type) -> bool {
    match ty {
        Type::Path(type_path) => {
            type_path.qself.is_none()
                && type_path
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "PhantomData")
        }
        Type::Paren(paren) => is_phantom_data(&paren.elem),
        Type::Group(group) => is_phantom_data(&group.elem),
        _ => false,
    }
}

fn format_entry(rel_path: &str, mod_stack: &[String], name: &str, rule: &str) -> String {
    if mod_stack.is_empty() {
        format!("{rel_path}::{name}|{rule}")
    } else {
        format!("{rel_path}::{}::{name}|{rule}", mod_stack.join("::"))
    }
}

fn derives_resource(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| meta_derives_resource(&attr.meta))
}

fn meta_derives_resource(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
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
        return items.iter().skip(1).any(meta_derives_resource);
    }
    if !list.path.is_ident("derive") {
        return false;
    }
    let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
    let Ok(paths) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    paths.iter().any(|path| {
        path.segments
            .last()
            .is_some_and(|segment| segment.ident == "Resource")
    })
}
