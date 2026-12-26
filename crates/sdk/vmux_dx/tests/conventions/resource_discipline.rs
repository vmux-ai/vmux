use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Fields, File, ImplItem, Item, ItemEnum, ItemMod, ItemStruct, Meta, Path as SynPath,
    Token, TraitItem, Type,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/resource_discipline.baseline";
const TEST_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/resource_discipline.rs";
const STRICT_ALLOWLIST_MARKER: &str = "fn is_allowlisted_resource";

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
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH));
    let current = collect_workspace_resource_violations(&root);
    let violations = evaluate_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "#[derive(Resource)] is restricted to (1) process-singleton OS/runtime/channel/wake/test handles, (2) derived O(1) indexes/caches/permissions/dispatchers & monotonic sequence counters, and (3) immutable startup *EnvConfig snapshots & zero-sized registration guards; model app state, UI state, and settings/configs as Entities + Components (shrink-only baseline in {BASELINE_REL_PATH}):\n{}",
        violations.join("\n")
    );
}

#[test]
fn resource_discipline_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let current = read_baseline(&root.join(BASELINE_REL_PATH));
    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base resource_discipline.baseline");
        let base_enforces_strict = load_base_file(&root, TEST_REL_PATH)
            .is_none_or(|source| source.contains(STRICT_ALLOWLIST_MARKER));
        let comparable_current = if base_enforces_strict {
            current
        } else {
            current
                .into_iter()
                .filter(|entry| is_legacy_suffix_entry(entry))
                .collect()
        };
        let added = evaluate_baseline_growth(&comparable_current, &base);
        assert!(
            added.is_empty(),
            "do not add entries to {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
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

#[test]
fn resource_discipline_ratchet_enforces_shrink_only_and_rejects_new_or_stale_entries() {
    let base_text = "\
crates/sdk/vmux_a/src/lib.rs::LegacyHandle|resource_handle
crates/sdk/vmux_a/src/lib.rs::LegacySettings|resource_config
crates/sdk/vmux_b/src/lib.rs::LegacyState|resource_app_state
";
    let base = parse_baseline(base_text).expect("valid baseline");
    assert!(evaluate_ratchet(&base, &base).is_empty());

    let grown = BTreeSet::from([
        "crates/sdk/vmux_a/src/lib.rs::LegacyHandle|resource_handle".to_string(),
        "crates/sdk/vmux_a/src/lib.rs::LegacySettings|resource_config".to_string(),
        "crates/sdk/vmux_a/src/lib.rs::NewDropdown|resource_app_state".to_string(),
        "crates/sdk/vmux_b/src/lib.rs::LegacyState|resource_app_state".to_string(),
    ]);
    let new_violations = evaluate_ratchet(&grown, &base);
    assert_eq!(new_violations.len(), 1);
    assert!(new_violations[0].contains("NewDropdown"));

    let shrunk = BTreeSet::from([
        "crates/sdk/vmux_a/src/lib.rs::LegacySettings|resource_config".to_string(),
        "crates/sdk/vmux_b/src/lib.rs::LegacyState|resource_app_state".to_string(),
    ]);
    let stale_violations = evaluate_ratchet(&shrunk, &base);
    assert_eq!(stale_violations.len(), 1);
    assert!(stale_violations[0].contains("stale"));

    let shrunk_base = parse_baseline(
        "\
crates/sdk/vmux_a/src/lib.rs::LegacySettings|resource_config
crates/sdk/vmux_b/src/lib.rs::LegacyState|resource_app_state
",
    )
    .expect("valid shrunk baseline");
    assert!(evaluate_ratchet(&shrunk, &shrunk_base).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_base, &base).is_empty());

    let grown_base = parse_baseline(
        "\
crates/sdk/vmux_a/src/lib.rs::LegacyHandle|resource_handle
crates/sdk/vmux_a/src/lib.rs::LegacySettings|resource_config
crates/sdk/vmux_a/src/lib.rs::NewDropdown|resource_app_state
crates/sdk/vmux_b/src/lib.rs::LegacyState|resource_app_state
",
    )
    .expect("valid grown baseline");
    let growth_violations = evaluate_baseline_growth(&grown_base, &base);
    assert_eq!(growth_violations.len(), 1);
    assert!(growth_violations[0].contains("NewDropdown"));

    for invalid in [
        "crates/sdk/vmux_b/src/a.rs::B|resource_registry\ncrates/sdk/vmux_a/src/a.rs::A|resource_registry\n",
        "crates/sdk/vmux_a/src/a.rs::A|resource_registry\ncrates/sdk/vmux_a/src/a.rs::A|resource_registry\n",
        "crates/sdk/vmux_a/src/a.rs::A|unknown_rule\n",
        "crates/sdk/vmux_a/src/a.rs|resource_registry\n",
        "website/src/a.rs::A|resource_registry\n",
    ] {
        assert!(parse_baseline(invalid).is_err(), "{invalid}");
    }
}

fn read_baseline(path: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_baseline(&text).expect("valid resource_discipline.baseline")
}

fn collect_workspace_resource_violations(root: &Path) -> BTreeSet<String> {
    let mut entries = BTreeSet::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if let Ok(file) = syn::parse_file(source) {
            entries.extend(collect_file_resource_violations(&rel, &file));
        }
    });
    entries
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

fn evaluate_ratchet(current: &BTreeSet<String>, baseline: &BTreeSet<String>) -> Vec<String> {
    let mut violations = Vec::new();
    for entry in current.difference(baseline) {
        violations.push(format!("{entry}: new non-allowlisted Resource"));
    }
    for entry in baseline.difference(current) {
        violations.push(format!(
            "{entry}: stale baseline entry; remove it from {BASELINE_REL_PATH}"
        ));
    }
    violations
}

fn evaluate_baseline_growth(current: &BTreeSet<String>, base: &BTreeSet<String>) -> Vec<String> {
    current
        .difference(base)
        .map(|entry| format!("{entry}: new baseline entry"))
        .collect()
}

fn is_legacy_suffix_entry(entry: &str) -> bool {
    let Some((_, rule)) = entry.split_once('|') else {
        return false;
    };
    FORBIDDEN_RESOURCE_SUFFIXES
        .iter()
        .any(|&(_, suffix_rule)| suffix_rule == rule)
}

fn parse_baseline(content: &str) -> Result<BTreeSet<String>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line_no = index + 1;
        let Some((target, rule)) = line.split_once('|') else {
            return Err(format!("line {line_no}: invalid baseline entry `{line}`"));
        };
        if rule.contains('|') || !is_valid_rule(rule) {
            return Err(format!("line {line_no}: invalid rule `{rule}`"));
        }
        let Some((file_path, item_path)) = target.split_once("::") else {
            return Err(format!("line {line_no}: missing `::TypeName` in `{line}`"));
        };
        if !file_path.starts_with("crates/")
            || !file_path.ends_with(".rs")
            || item_path.is_empty()
            || item_path.starts_with(':')
            || item_path.ends_with(':')
        {
            return Err(format!("line {line_no}: invalid target `{target}`"));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!("line {line_no}: unsorted `{line}` after `{prev}`"));
        }
        previous = Some(line);
        entries.insert(line.to_string());
    }
    Ok(entries)
}

fn is_valid_rule(rule: &str) -> bool {
    matches!(
        rule,
        RULE_REGISTRY
            | RULE_MANAGER
            | RULE_POOL
            | RULE_STORE
            | RULE_HANDLE
            | RULE_CONFIG
            | RULE_APP_STATE
    )
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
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
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).ok())
        .flatten()
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(n) => &n.attrs,
        Item::Enum(n) => &n.attrs,
        Item::ExternCrate(n) => &n.attrs,
        Item::Fn(n) => &n.attrs,
        Item::ForeignMod(n) => &n.attrs,
        Item::Impl(n) => &n.attrs,
        Item::Macro(n) => &n.attrs,
        Item::Mod(n) => &n.attrs,
        Item::Static(n) => &n.attrs,
        Item::Struct(n) => &n.attrs,
        Item::Trait(n) => &n.attrs,
        Item::TraitAlias(n) => &n.attrs,
        Item::Type(n) => &n.attrs,
        Item::Union(n) => &n.attrs,
        Item::Use(n) => &n.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(n) => &n.attrs,
        ImplItem::Fn(n) => &n.attrs,
        ImplItem::Type(n) => &n.attrs,
        ImplItem::Macro(n) => &n.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(n) => &n.attrs,
        TraitItem::Fn(n) => &n.attrs,
        TraitItem::Type(n) => &n.attrs,
        TraitItem::Macro(n) => &n.attrs,
        _ => &[],
    }
}

fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .any(|a| a.path().segments.last().is_some_and(|s| s.ident == "test"))
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && matches!(&attr.meta, Meta::List(list) if parser
                .parse2(list.tokens.clone())
                .is_ok_and(|items| items.len() == 1 && cfg_requires_test(&items[0])))
    })
}

fn cfg_requires_test(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if list.path.is_ident("not") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    (list.path.is_ident("all") && items.iter().any(cfg_requires_test))
        || (list.path.is_ident("any") && !items.is_empty() && items.iter().all(cfg_requires_test))
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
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
            if !matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches" | "lints"
            ) {
                walk_production_sources(&path, root, visit_file);
            }
            continue;
        }
        if !name.ends_with(".rs")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(root)
            && let Ok(source) = fs::read_to_string(&path)
        {
            visit_file(rel, &source);
        }
    }
}
