use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, File, ImplItem, Item, ItemEnum, ItemFn, ItemMod, ItemStruct, Meta, Path as SynPath,
    Token, TraitItem,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/component_naming.baseline";
const VMUX_UI_SRC_REL: &str = "crates/sdk/vmux_ui/src";

const RULE_MARKER: &str = "component_marker";
const RULE_FLAG: &str = "component_flag";
const RULE_RESULT: &str = "component_result";
const RULE_REQUEST: &str = "component_request";
const RULE_VMUX_UI_DOMAIN: &str = "vmux_ui_product_domain";

const FORBIDDEN_COMPONENT_SUFFIXES: &[(&str, &str)] = &[
    ("Marker", RULE_MARKER),
    ("Flag", RULE_FLAG),
    ("Result", RULE_RESULT),
    ("Request", RULE_REQUEST),
];

const FORBIDDEN_VMUX_UI_PREFIXES: &[&str] = &["Acp", "Agent", "Branch", "Browser"];

#[test]
fn ecs_component_naming_does_not_regress() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH))
        .into_iter()
        .filter(|entry| !entry.ends_with(&format!("|{RULE_VMUX_UI_DOMAIN}")))
        .collect::<BTreeSet<_>>();
    let current = collect_workspace_component_suffix_violations(&root);
    let violations = evaluate_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "ECS Component types must omit *Marker/*Flag suffixes, use *Outcome instead of *Result, and reserve *Request for Message/EntityEvent intent (shrink-only baseline in {BASELINE_REL_PATH}):\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_ui_has_no_new_product_domain_components() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH))
        .into_iter()
        .filter(|entry| entry.ends_with(&format!("|{RULE_VMUX_UI_DOMAIN}")))
        .collect::<BTreeSet<_>>();
    let current = collect_vmux_ui_domain_components(&root);
    let violations = evaluate_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "crates/sdk/vmux_ui/src must remain domain-agnostic (no new Acp*/Agent*/Branch*/Browser* #[component] functions; shrink-only baseline in {BASELINE_REL_PATH}):\n{}",
        violations.join("\n")
    );
}

#[test]
fn component_naming_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let current = read_baseline(&root.join(BASELINE_REL_PATH));
    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base component_naming.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add entries to {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn component_naming_rejects_forbidden_suffixes_and_allows_legitimate_types() {
    let source = r#"
        #[derive(Component)]
        struct PaneMarker;

        #[derive(bevy_ecs::prelude::Component, Clone)]
        struct DirtyFlag(bool);

        #[derive(bevy::prelude::Component)]
        enum SyncResult {
            Ok,
            Failed,
        }

        #[cfg_attr(feature = "ecs", derive(Component))]
        struct PendingFetchRequest;

        #[derive(Component)]
        struct Focused;

        #[derive(Component)]
        struct FetchOutcome;

        #[derive(Component)]
        struct PendingFetch;

        #[derive(Message)]
        struct RefreshRequest;

        #[derive(EntityEvent)]
        struct CloseRequest {
            entity: Entity,
        }

        #[derive(Event)]
        struct ReloadRequest;

        #[derive(Resource)]
        struct ActiveFlag(bool);

        struct PlainMarker;

        #[cfg(test)]
        #[derive(Component)]
        struct TestOnlyMarker;

        #[cfg_attr(test, derive(Component))]
        struct TestDeriveFlag;

        #[cfg(test)]
        mod tests {
            #[derive(Component)]
            struct InTestModRequest;
        }

        #[test]
        fn unit_test() {
            #[derive(Component)]
            struct InTestFnResult;
        }
    "#;
    let file = syn::parse_file(source).expect("parse component fixture");
    let found =
        collect_file_component_suffix_violations("crates/sdk/vmux_sample/src/lib.rs", &file);
    assert_eq!(
        found,
        BTreeSet::from([
            "crates/sdk/vmux_sample/src/lib.rs::DirtyFlag|component_flag".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::PaneMarker|component_marker".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::PendingFetchRequest|component_request".to_string(),
            "crates/sdk/vmux_sample/src/lib.rs::SyncResult|component_result".to_string(),
        ])
    );

    let test_only_file =
        syn::parse_file("#![cfg(test)]\n#[derive(Component)]\nstruct FileTestMarker;\n")
            .expect("parse test-only file");
    assert!(
        collect_file_component_suffix_violations(
            "crates/sdk/vmux_sample/src/lib.rs",
            &test_only_file
        )
        .is_empty()
    );
}

#[test]
fn vmux_ui_domain_guard_rejects_product_prefixed_components_and_ignores_generic_and_test_ones() {
    let source = r#"
        #[component]
        pub fn AgentBar() -> Element {
            todo!()
        }

        #[dioxus::prelude::component]
        fn AcpBadge() -> Element {
            todo!()
        }

        #[cfg_attr(not(test), component)]
        pub fn BranchSelector() -> Element {
            todo!()
        }

        #[component]
        fn BrowserFrame() -> Element {
            todo!()
        }

        #[component]
        pub fn Button() -> Element {
            todo!()
        }

        fn AgentHelper() {}

        #[cfg(test)]
        #[component]
        fn AgentTestFixture() -> Element {
            todo!()
        }

        #[cfg(test)]
        mod tests {
            #[component]
            fn BrowserMenu() -> Element {
                todo!()
            }
        }
    "#;
    let file = syn::parse_file(source).expect("parse vmux_ui fixture");
    let found = collect_file_vmux_ui_domain_components("crates/sdk/vmux_ui/src/bar.rs", &file);
    assert_eq!(
        found,
        BTreeSet::from([
            "crates/sdk/vmux_ui/src/bar.rs::AcpBadge|vmux_ui_product_domain".to_string(),
            "crates/sdk/vmux_ui/src/bar.rs::AgentBar|vmux_ui_product_domain".to_string(),
            "crates/sdk/vmux_ui/src/bar.rs::BranchSelector|vmux_ui_product_domain".to_string(),
            "crates/sdk/vmux_ui/src/bar.rs::BrowserFrame|vmux_ui_product_domain".to_string(),
        ])
    );
}

#[test]
fn component_naming_ratchet_enforces_shrink_only_and_rejects_new_or_stale_entries() {
    let base_text = "\
crates/sdk/vmux_a/src/lib.rs::LegacyMarker|component_marker
crates/sdk/vmux_ui/src/bar.rs::AgentBar|vmux_ui_product_domain
";
    let base = parse_baseline(base_text).expect("valid baseline");
    assert!(evaluate_ratchet(&base, &base).is_empty());

    let grown = BTreeSet::from([
        "crates/sdk/vmux_a/src/lib.rs::LegacyMarker|component_marker".to_string(),
        "crates/sdk/vmux_a/src/lib.rs::NewFlag|component_flag".to_string(),
        "crates/sdk/vmux_ui/src/bar.rs::AgentBar|vmux_ui_product_domain".to_string(),
    ]);
    let new_violations = evaluate_ratchet(&grown, &base);
    assert_eq!(new_violations.len(), 1);
    assert!(new_violations[0].contains("NewFlag"));

    let shrunk = BTreeSet::from([
        "crates/sdk/vmux_ui/src/bar.rs::AgentBar|vmux_ui_product_domain".to_string(),
    ]);
    let stale_violations = evaluate_ratchet(&shrunk, &base);
    assert_eq!(stale_violations.len(), 1);
    assert!(stale_violations[0].contains("stale"));

    let shrunk_base =
        parse_baseline("crates/sdk/vmux_ui/src/bar.rs::AgentBar|vmux_ui_product_domain\n")
            .expect("valid shrunk baseline");
    assert!(evaluate_ratchet(&shrunk, &shrunk_base).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_base, &base).is_empty());

    let grown_base = parse_baseline(
        "\
crates/sdk/vmux_a/src/lib.rs::LegacyMarker|component_marker
crates/sdk/vmux_a/src/lib.rs::NewFlag|component_flag
crates/sdk/vmux_ui/src/bar.rs::AgentBar|vmux_ui_product_domain
",
    )
    .expect("valid grown baseline");
    let growth_violations = evaluate_baseline_growth(&grown_base, &base);
    assert_eq!(growth_violations.len(), 1);
    assert!(growth_violations[0].contains("NewFlag"));

    for invalid in [
        "crates/sdk/vmux_b/src/a.rs::B|component_marker\ncrates/sdk/vmux_a/src/a.rs::A|component_marker\n",
        "crates/sdk/vmux_a/src/a.rs::A|component_marker\ncrates/sdk/vmux_a/src/a.rs::A|component_marker\n",
        "crates/sdk/vmux_a/src/a.rs::A|unknown_rule\n",
        "crates/sdk/vmux_a/src/a.rs|component_marker\n",
        "crates/sdk/vmux_a/src/a.rs::A|vmux_ui_product_domain\n",
        "website/src/a.rs::A|component_marker\n",
    ] {
        assert!(parse_baseline(invalid).is_err(), "{invalid}");
    }
}

fn read_baseline(path: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_baseline(&text).expect("valid component_naming.baseline")
}

fn collect_workspace_component_suffix_violations(root: &Path) -> BTreeSet<String> {
    let mut entries = BTreeSet::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if let Ok(file) = syn::parse_file(source) {
            entries.extend(collect_file_component_suffix_violations(&rel, &file));
        }
    });
    entries
}

fn collect_vmux_ui_domain_components(root: &Path) -> BTreeSet<String> {
    let mut entries = BTreeSet::new();
    let ui_src = root.join(VMUX_UI_SRC_REL);
    walk_production_sources(&ui_src, root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if let Ok(file) = syn::parse_file(source) {
            entries.extend(collect_file_vmux_ui_domain_components(&rel, &file));
        }
    });
    entries
}

fn collect_file_component_suffix_violations(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut visitor = ComponentSuffixVisitor {
        rel_path,
        mod_stack: Vec::new(),
        entries: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.entries
}

fn collect_file_vmux_ui_domain_components(rel_path: &str, file: &File) -> BTreeSet<String> {
    let mut visitor = VmuxUiComponentVisitor {
        rel_path,
        mod_stack: Vec::new(),
        entries: BTreeSet::new(),
    };
    visitor.visit_file(file);
    visitor.entries
}

struct ComponentSuffixVisitor<'a> {
    rel_path: &'a str,
    mod_stack: Vec<String>,
    entries: BTreeSet<String>,
}

impl ComponentSuffixVisitor<'_> {
    fn record_if_forbidden(&mut self, attrs: &[Attribute], ident: &syn::Ident) {
        if !derives_component(attrs) {
            return;
        }
        let name = ident.to_string();
        for &(suffix, rule) in FORBIDDEN_COMPONENT_SUFFIXES {
            if name.ends_with(suffix) {
                self.entries
                    .insert(format_entry(self.rel_path, &self.mod_stack, &name, rule));
                return;
            }
        }
    }
}

impl<'ast> Visit<'ast> for ComponentSuffixVisitor<'_> {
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
        self.record_if_forbidden(&item.attrs, &item.ident);
        visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        self.record_if_forbidden(&item.attrs, &item.ident);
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

struct VmuxUiComponentVisitor<'a> {
    rel_path: &'a str,
    mod_stack: Vec<String>,
    entries: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for VmuxUiComponentVisitor<'_> {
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

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        if has_component_attr(&item.attrs) {
            let name = item.sig.ident.to_string();
            if FORBIDDEN_VMUX_UI_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                self.entries.insert(format_entry(
                    self.rel_path,
                    &self.mod_stack,
                    &name,
                    RULE_VMUX_UI_DOMAIN,
                ));
            }
        }
        visit::visit_item_fn(self, item);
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

fn format_entry(rel_path: &str, mod_stack: &[String], name: &str, rule: &str) -> String {
    if mod_stack.is_empty() {
        format!("{rel_path}::{name}|{rule}")
    } else {
        format!("{rel_path}::{}::{name}|{rule}", mod_stack.join("::"))
    }
}

fn derives_component(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| meta_derives_component(&attr.meta))
}

fn meta_derives_component(meta: &Meta) -> bool {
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
        return items.iter().skip(1).any(meta_derives_component);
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
            .is_some_and(|segment| segment.ident == "Component")
    })
}

fn has_component_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| meta_is_component_attr(&attr.meta))
}

fn meta_is_component_attr(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "component"),
        Meta::List(list) => {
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
                return items.iter().skip(1).any(meta_is_component_attr);
            }
            list.path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "component")
        }
        Meta::NameValue(_) => false,
    }
}

fn evaluate_ratchet(current: &BTreeSet<String>, baseline: &BTreeSet<String>) -> Vec<String> {
    let mut violations = Vec::new();
    for entry in current.difference(baseline) {
        violations.push(format!("{entry}: new forbidden component name"));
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
        if rule == RULE_VMUX_UI_DOMAIN && !file_path.starts_with(&format!("{VMUX_UI_SRC_REL}/")) {
            return Err(format!(
                "line {line_no}: `{RULE_VMUX_UI_DOMAIN}` entry must be under `{VMUX_UI_SRC_REL}/`"
            ));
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
        RULE_MARKER | RULE_FLAG | RULE_RESULT | RULE_REQUEST | RULE_VMUX_UI_DOMAIN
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
