use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{Attribute, File, Item, ItemImpl, Lit, LitStr, Macro, Visibility};

use super::ratchet_baseline::{
    assert_counts_baseline_shrink_only, assert_set_baseline_shrink_only, evaluate_count_ratchet,
    evaluate_set_ratchet, read_counts_baseline, read_set_baseline, relative_path, sdk_crate_dirs,
};
use super::{Workspace, cfg_test, test_source, walk};

const OPS_WRAPPERS_BASELINE_REL: &str =
    "crates/sdk/vmux_dx/tests/conventions/sdk_ops_wrappers.baseline";
const PRODUCT_LEAKS_BASELINE_REL: &str =
    "crates/sdk/vmux_dx/tests/conventions/sdk_product_leaks.baseline";
const MULTI_ENTRY_PLUGINS_BASELINE_REL: &str =
    "crates/sdk/vmux_dx/tests/conventions/sdk_multi_entry_plugins.baseline";
const UI_EVENTS_BASELINE_REL: &str = "crates/sdk/vmux_dx/tests/conventions/sdk_ui_events.baseline";
const DUPLICATE_PREFIXES_BASELINE_REL: &str =
    "crates/sdk/vmux_dx/tests/conventions/sdk_duplicate_prefixes.baseline";

const WRAPPER_SUFFIXES: &[&str] = &["Helper", "Helpers", "Mut", "Ops", "SenderInner"];

const MODE_PLUGIN_SUFFIXES: &[&str] = &[
    "ClientPlugin",
    "DesktopPlugin",
    "HeadlessPlugin",
    "HostPlugin",
    "MobilePlugin",
    "NativePlugin",
    "TuiPlugin",
    "UiPlugin",
    "WebPlugin",
];

#[test]
fn sdk_no_ops_mut_helper_wrappers() {
    let root = Workspace::current().0;
    let baseline_path = root.join(OPS_WRAPPERS_BASELINE_REL);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; SDK crates are permanently locked at 0 `*Ops`/`*Mut`/`*Helper`/`*Helpers`/`*SenderInner` wrapper structs (VMX-1047)",
        baseline_path.display()
    );
    let mut current = BTreeSet::new();
    for (_, dir) in sdk_crate_dirs(&root) {
        walk(&dir.join("src"), &mut |path, source| {
            if test_source(path) {
                return;
            }
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            let rel = relative_path(&root, path);
            collect_wrapper_structs(&rel, &file.items, &mut current);
        });
    }
    let violations: Vec<String> = current.into_iter().collect();
    assert!(
        violations.is_empty(),
        "SDK crates are permanently locked at 0 `*Ops`/`*Mut`/`*Helper`/`*Helpers`/`*SenderInner` wrapper structs (VMX-1047):\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_no_product_routes_or_manifests() {
    let root = Workspace::current().0;
    let baseline_path = root.join(PRODUCT_LEAKS_BASELINE_REL);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; SDK crates are permanently locked at 0 `vmux://` product routes and `pages:`/`demos:` manifest blocks (VMX-1047)",
        baseline_path.display()
    );
    let mut current = BTreeMap::new();
    for (_, dir) in sdk_crate_dirs(&root) {
        walk(&dir.join("src"), &mut |path, source| {
            if test_source(path) {
                return;
            }
            let rel = relative_path(&root, path);
            if rel == "crates/sdk/vmux_api/src/route.rs" {
                return;
            }
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            let count = count_vmux_scheme_literals(&file);
            if count > 0 {
                current.insert(rel, count);
            }
        });
        let ron_path = dir.join("src/vmux.ron");
        if let Ok(content) = fs::read_to_string(&ron_path) {
            let count = count_product_manifest_blocks(&content);
            if count > 0 {
                current.insert(relative_path(&root, &ron_path), count);
            }
        }
    }
    let violations: Vec<String> = current
        .into_iter()
        .map(|(path, count)| format!("{path}: {count}"))
        .collect();
    assert!(
        violations.is_empty(),
        "SDK crates are permanently locked at 0 `vmux://` product routes and `pages:`/`demos:` manifest blocks (VMX-1047):\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_single_entry_plugin() {
    let root = Workspace::current().0;
    let baseline = read_set_baseline(&root.join(MULTI_ENTRY_PLUGINS_BASELINE_REL));
    let mut current = BTreeSet::new();
    for (crate_name, dir) in sdk_crate_dirs(&root) {
        if crate_name == "vmux_sdk" {
            continue;
        }
        let mut plugins = BTreeSet::new();
        walk(&dir.join("src"), &mut |path, source| {
            if test_source(path) {
                return;
            }
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            collect_pub_plugins(&file.items, &mut plugins);
        });
        for entry in collect_mode_multi_entry_plugins(&crate_name, &plugins) {
            current.insert(entry);
        }
    }
    let violations = evaluate_set_ratchet(&current, &baseline, MULTI_ENTRY_PLUGINS_BASELINE_REL);
    assert!(
        violations.is_empty(),
        "SDK crates must not add new mode-variant multi-entry plugins (`*HostPlugin`/`*TuiPlugin`/`*UiPlugin`/etc.) above {MULTI_ENTRY_PLUGINS_BASELINE_REL}:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_ui_event_headless_parity() {
    let root = Workspace::current().0;
    let baseline = read_counts_baseline(&root.join(UI_EVENTS_BASELINE_REL));
    let mut current = BTreeMap::new();
    for (crate_name, dir) in sdk_crate_dirs(&root) {
        let mut count = 0;
        walk(&dir.join("src"), &mut |path, source| {
            if test_source(path) {
                return;
            }
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            count += count_ui_event_items(&file.items);
        });
        if count > 0 {
            current.insert(crate_name, count);
        }
    }
    let violations = evaluate_count_ratchet(&current, &baseline, UI_EVENTS_BASELINE_REL);
    assert!(
        violations.is_empty(),
        "SDK crates must not add new `#[ui_event]` contracts without headless parity above {UI_EVENTS_BASELINE_REL}:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_no_duplicate_crate_prefix() {
    let root = Workspace::current().0;
    let baseline = read_counts_baseline(&root.join(DUPLICATE_PREFIXES_BASELINE_REL));
    let mut current = BTreeMap::new();
    for (crate_name, dir) in sdk_crate_dirs(&root) {
        let Some(prefix) = crate_domain_prefix(&crate_name) else {
            continue;
        };
        let mut count = 0;
        walk(&dir.join("src"), &mut |path, source| {
            if test_source(path) {
                return;
            }
            let Ok(file) = syn::parse_file(source) else {
                return;
            };
            count += count_duplicate_prefix_items(&file.items, &prefix);
        });
        if count > 0 {
            current.insert(crate_name, count);
        }
    }
    let violations = evaluate_count_ratchet(&current, &baseline, DUPLICATE_PREFIXES_BASELINE_REL);
    assert!(
        violations.is_empty(),
        "SDK crates must not add public types repeating their crate domain prefix above {DUPLICATE_PREFIXES_BASELINE_REL}:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_api_tier2_baselines_are_sorted_and_shrink_only() {
    let root = Workspace::current().0;
    assert!(
        !root.join(OPS_WRAPPERS_BASELINE_REL).exists(),
        "sdk_ops_wrappers debt is permanently retired; do not restore {OPS_WRAPPERS_BASELINE_REL}"
    );
    assert!(
        !root.join(PRODUCT_LEAKS_BASELINE_REL).exists(),
        "sdk_product_leaks debt is permanently retired; do not restore {PRODUCT_LEAKS_BASELINE_REL}"
    );
    assert_set_baseline_shrink_only(&root, MULTI_ENTRY_PLUGINS_BASELINE_REL);
    assert_counts_baseline_shrink_only(&root, UI_EVENTS_BASELINE_REL);
    assert_counts_baseline_shrink_only(&root, DUPLICATE_PREFIXES_BASELINE_REL);
}

fn collect_wrapper_structs(rel: &str, items: &[Item], out: &mut BTreeSet<String>) {
    for item in items {
        match item {
            Item::Struct(item_struct)
                if !cfg_test(&item_struct.attrs)
                    && matches!(item_struct.vis, Visibility::Public(_)) =>
            {
                let name = item_struct.ident.to_string();
                if WRAPPER_SUFFIXES.iter().any(|suffix| name.ends_with(suffix)) {
                    out.insert(format!("{rel}|{name}"));
                }
            }
            Item::Mod(item_mod) if !cfg_test(&item_mod.attrs) => {
                if let Some((_, inner)) = &item_mod.content {
                    collect_wrapper_structs(rel, inner, out);
                }
            }
            _ => {}
        }
    }
}

struct SchemeLiteralVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for SchemeLiteralVisitor {
    fn visit_item(&mut self, item: &'ast Item) {
        if item_has_cfg_test(item) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        if cfg_test(&item.attrs) {
            return;
        }
        visit::visit_item_impl(self, item);
    }

    fn visit_lit(&mut self, lit: &'ast Lit) {
        if let Lit::Str(value) = lit
            && value.value().to_ascii_lowercase().contains("vmux://")
        {
            self.count += 1;
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.count += count_vmux_scheme_in_tokens(mac.tokens.clone());
    }
}

fn item_has_cfg_test(item: &Item) -> bool {
    match item {
        Item::Const(node) => cfg_test(&node.attrs),
        Item::Enum(node) => cfg_test(&node.attrs),
        Item::Fn(node) => cfg_test(&node.attrs),
        Item::Impl(node) => cfg_test(&node.attrs),
        Item::Mod(node) => cfg_test(&node.attrs),
        Item::Static(node) => cfg_test(&node.attrs),
        Item::Struct(node) => cfg_test(&node.attrs),
        Item::Trait(node) => cfg_test(&node.attrs),
        Item::Type(node) => cfg_test(&node.attrs),
        Item::Use(node) => cfg_test(&node.attrs),
        _ => false,
    }
}

fn count_vmux_scheme_literals(file: &File) -> usize {
    let mut visitor = SchemeLiteralVisitor { count: 0 };
    visitor.visit_file(file);
    visitor.count
}

fn count_vmux_scheme_in_tokens(tokens: TokenStream) -> usize {
    let mut count = 0;
    for tree in tokens {
        match tree {
            TokenTree::Group(group) => count += count_vmux_scheme_in_tokens(group.stream()),
            TokenTree::Literal(literal) => {
                if let Ok(parsed) = syn::parse_str::<LitStr>(&literal.to_string())
                    && parsed.value().to_ascii_lowercase().contains("vmux://")
                {
                    count += 1;
                }
            }
            TokenTree::Ident(_) | TokenTree::Punct(_) => {}
        }
    }
    count
}

fn count_product_manifest_blocks(content: &str) -> usize {
    content
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with("pages:") || trimmed.starts_with("demos:")
        })
        .count()
}

fn collect_pub_plugins(items: &[Item], out: &mut BTreeSet<String>) {
    for item in items {
        match item {
            Item::Struct(item_struct)
                if !cfg_test(&item_struct.attrs)
                    && matches!(item_struct.vis, Visibility::Public(_)) =>
            {
                let name = item_struct.ident.to_string();
                if name.ends_with("Plugin") {
                    out.insert(name);
                }
            }
            Item::Mod(item_mod) if !cfg_test(&item_mod.attrs) => {
                if let Some((_, inner)) = &item_mod.content {
                    collect_pub_plugins(inner, out);
                }
            }
            _ => {}
        }
    }
}

fn collect_mode_multi_entry_plugins(crate_name: &str, plugins: &BTreeSet<String>) -> Vec<String> {
    if plugins.len() <= 1 {
        return Vec::new();
    }
    plugins
        .iter()
        .filter(|name| {
            MODE_PLUGIN_SUFFIXES
                .iter()
                .any(|suffix| name.ends_with(suffix))
        })
        .map(|name| format!("{crate_name}|{name}"))
        .collect()
}

fn has_ui_event_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().segments.last().is_some_and(|seg| {
            matches!(
                seg.ident.to_string().as_str(),
                "ui_event" | "ui_event_variants"
            )
        })
    })
}

fn count_ui_event_items(items: &[Item]) -> usize {
    let mut count = 0;
    for item in items {
        match item {
            Item::Struct(node) if !cfg_test(&node.attrs) && has_ui_event_attr(&node.attrs) => {
                count += 1;
            }
            Item::Enum(node) if !cfg_test(&node.attrs) && has_ui_event_attr(&node.attrs) => {
                count += 1;
            }
            Item::Mod(node) if !cfg_test(&node.attrs) => {
                if let Some((_, inner)) = &node.content {
                    count += count_ui_event_items(inner);
                }
            }
            _ => {}
        }
    }
    count
}

fn crate_domain_prefix(crate_name: &str) -> Option<String> {
    let domain = crate_name.strip_prefix("vmux_")?;
    let mut pascal = String::new();
    for word in domain.split('_') {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            pascal.push(first.to_ascii_uppercase());
            pascal.push_str(chars.as_str());
        }
    }
    (!pascal.is_empty()).then_some(pascal)
}

fn is_duplicate_prefix_ident(ident: &str, prefix: &str) -> bool {
    if ident.contains("Plugin") || ident.ends_with("Error") || ident.ends_with("Set") {
        return false;
    }
    ident
        .strip_prefix(prefix)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|ch| ch.is_ascii_uppercase())
}

fn count_duplicate_prefix_items(items: &[Item], prefix: &str) -> usize {
    let mut count = 0;
    for item in items {
        match item {
            Item::Struct(node)
                if !cfg_test(&node.attrs)
                    && matches!(node.vis, Visibility::Public(_))
                    && is_duplicate_prefix_ident(&node.ident.to_string(), prefix) =>
            {
                count += 1;
            }
            Item::Enum(node)
                if !cfg_test(&node.attrs)
                    && matches!(node.vis, Visibility::Public(_))
                    && is_duplicate_prefix_ident(&node.ident.to_string(), prefix) =>
            {
                count += 1;
            }
            Item::Trait(node)
                if !cfg_test(&node.attrs)
                    && matches!(node.vis, Visibility::Public(_))
                    && is_duplicate_prefix_ident(&node.ident.to_string(), prefix) =>
            {
                count += 1;
            }
            Item::Mod(node) if !cfg_test(&node.attrs) => {
                if let Some((_, inner)) = &node.content {
                    count += count_duplicate_prefix_items(inner, prefix);
                }
            }
            _ => {}
        }
    }
    count
}

#[test]
fn sdk_api_tier2_detectors_match_expected_items_and_ignore_tests() {
    let file = syn::parse_file(
        r#"
        pub struct FooOps;
        pub struct FooMut;
        pub struct FooHelper;
        pub struct FooSenderInner;
        pub struct FooPlugin;
        pub struct FooHostPlugin;
        pub struct FooError;
        pub struct FooSet;
        pub struct Foo;
        pub struct FooState;

        #[vmux_api::ui_event]
        pub struct FooClick;

        const ROUTE: &str = "vmux://settings/";
        fn make() -> String { format!("vmux://tools/{}", 1) }

        #[cfg(test)]
        mod tests {
            pub struct IgnoredOps;
            #[vmux_api::ui_event]
            pub struct IgnoredEvent;
            const TEST_URL: &str = "vmux://test/";
        }
        "#,
    )
    .expect("parse fixture");

    let mut wrappers = BTreeSet::new();
    collect_wrapper_structs("src/lib.rs", &file.items, &mut wrappers);
    assert_eq!(wrappers.len(), 4);
    assert_eq!(count_vmux_scheme_literals(&file), 2);
    assert_eq!(
        count_product_manifest_blocks("(\n    pages: [],\n    demos: [],\n)\n"),
        2
    );

    let mut plugins = BTreeSet::new();
    collect_pub_plugins(&file.items, &mut plugins);
    assert_eq!(
        collect_mode_multi_entry_plugins("vmux_foo", &plugins),
        vec!["vmux_foo|FooHostPlugin".to_string()]
    );
    assert_eq!(count_ui_event_items(&file.items), 1);
    assert_eq!(count_duplicate_prefix_items(&file.items, "Foo"), 6);
}
