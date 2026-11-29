use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, ImplItem, Item, ItemImpl, Meta, Token};

use super::compiler_inputs::CompilerInputs;
use super::{Workspace, audit_module_layout};

const MAX_PRODUCTION_CODE_LINES: usize = 500;
const MAX_INLINE_TEST_LINES: usize = 300;
const MAX_STANDALONE_TEST_LINES: usize = 1000;
const MAX_PLUGINS_PER_FILE: usize = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ProductionFileStats {
    prod_lines: usize,
    inline_test_lines: usize,
    plugins: usize,
}

#[test]
fn files_stay_within_bevy_aligned_size_and_plugin_budgets() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    let mut base_sources: BTreeMap<String, Option<String>> = BTreeMap::new();

    walk_audited_sources(&crates_dir, &root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if is_standalone_test_file(rel_path) {
            let current = source.lines().count();
            if current <= MAX_STANDALONE_TEST_LINES {
                return;
            }
            let base = base_sources
                .entry(rel.clone())
                .or_insert_with(|| load_base_source(&root, &rel))
                .as_deref()
                .map(|text| text.lines().count());
            if let Some(error) = evaluate_standalone_test_size(&rel, current, base) {
                violations.push(error);
            }
            return;
        }

        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let current = collect_production_file_stats(&file);
        if current.prod_lines <= MAX_PRODUCTION_CODE_LINES
            && current.inline_test_lines <= MAX_INLINE_TEST_LINES
            && current.plugins <= MAX_PLUGINS_PER_FILE
        {
            return;
        }
        let base = base_sources
            .entry(rel.clone())
            .or_insert_with(|| load_base_source(&root, &rel))
            .as_deref()
            .and_then(|text| syn::parse_file(text).ok())
            .map(|parsed| collect_production_file_stats(&parsed));
        violations.extend(evaluate_production_file(&rel, current, base));
    });

    assert!(
        violations.is_empty(),
        "files must stay within Bevy-aligned size and single-plugin budgets:\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_file_stats_split_production_lines_inline_tests_and_plugins() {
    let file = syn::parse_file(
        r#"
        use bevy::prelude::*;

        pub struct FirstPlugin;

        impl Plugin for FirstPlugin {
            fn build(&self, _app: &mut App) {}
        }

        #[cfg(not(test))]
        fn production_only() -> usize {
            1
        }

        struct SecondPlugin;

        impl bevy_app::Plugin for SecondPlugin {
            fn build(&self, _app: &mut App) {}
        }

        #[cfg(test)]
        mod tests {
            use super::*;

            struct TestPlugin;

            impl Plugin for TestPlugin {
                fn build(&self, _app: &mut App) {}
            }

            #[test]
            fn smoke() {
                assert_eq!(1, 1);
            }
        }
        "#,
    )
    .unwrap();

    let stats = collect_production_file_stats(&file);
    assert_eq!(stats.plugins, 2);
    assert_eq!(stats.prod_lines, 13);
    assert_eq!(stats.inline_test_lines, 12);
}

#[test]
fn file_size_ratchet_allows_unchanged_or_shrinking_legacy_and_rejects_growth() {
    let current = ProductionFileStats {
        prod_lines: 620,
        inline_test_lines: 420,
        plugins: 2,
    };
    let same = current;
    assert!(evaluate_production_file("crates/x/src/a.rs", current, Some(same)).is_empty());

    let larger_base = ProductionFileStats {
        prod_lines: 650,
        inline_test_lines: 450,
        plugins: 3,
    };
    assert!(evaluate_production_file("crates/x/src/a.rs", current, Some(larger_base)).is_empty());

    let smaller_base = ProductionFileStats {
        prod_lines: 619,
        inline_test_lines: 419,
        plugins: 1,
    };
    let errors = evaluate_production_file("crates/x/src/a.rs", current, Some(smaller_base));
    assert_eq!(errors.len(), 3);

    let new_file_errors = evaluate_production_file("crates/x/src/new.rs", current, None);
    assert_eq!(new_file_errors.len(), 3);

    let within_budget = ProductionFileStats {
        prod_lines: 500,
        inline_test_lines: 300,
        plugins: 1,
    };
    assert!(evaluate_production_file("crates/x/src/ok.rs", within_budget, None).is_empty());

    assert!(evaluate_standalone_test_size("crates/x/tests/t.rs", 1200, Some(1200)).is_none());
    assert!(evaluate_standalone_test_size("crates/x/tests/t.rs", 1150, Some(1200)).is_none());
    assert!(evaluate_standalone_test_size("crates/x/tests/t.rs", 1201, Some(1200)).is_some());
    assert!(evaluate_standalone_test_size("crates/x/tests/t.rs", 1001, Some(990)).is_some());
    assert!(evaluate_standalone_test_size("crates/x/tests/new.rs", 1001, None).is_some());
    assert!(evaluate_standalone_test_size("crates/x/tests/ok.rs", 1000, None).is_none());
}

#[test]
fn standalone_test_file_classification_matches_test_paths() {
    assert!(is_standalone_test_file(Path::new(
        "crates/feature/vmux_dx/tests/conventions.rs"
    )));
    assert!(is_standalone_test_file(Path::new(
        "crates/feature/vmux_vault/src/storage/tests.rs"
    )));
    assert!(is_standalone_test_file(Path::new(
        "crates/feature/vmux_layout/src/host/pane/focus_test.rs"
    )));
    assert!(!is_standalone_test_file(Path::new(
        "crates/feature/vmux_layout/src/host/pane.rs"
    )));
}

#[test]
fn module_layout_allows_sibling_tests_file_and_rejects_single_production_child() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    std::fs::write(root.join("alpha.rs"), "mod tests;\n").unwrap();
    std::fs::create_dir(root.join("alpha")).unwrap();
    std::fs::write(root.join("alpha/tests.rs"), "").unwrap();

    std::fs::write(root.join("beta.rs"), "mod only;\n").unwrap();
    std::fs::create_dir(root.join("beta")).unwrap();
    std::fs::write(root.join("beta/only.rs"), "").unwrap();

    let mut violations = Vec::new();
    audit_module_layout(root, &mut violations);

    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("beta"));
}

pub(super) fn load_base_source(root: &Path, rel: &str) -> Option<String> {
    let output = Command::new("git")
        .args(["show", &format!("origin/main:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

pub(super) fn collect_token_lines(stream: TokenStream, lines: &mut BTreeSet<usize>) {
    for tree in stream {
        match tree {
            TokenTree::Group(group) => {
                let open = group.span_open();
                let close = group.span_close();
                if open.start().line > 0 {
                    lines.insert(open.start().line);
                }
                if close.end().line > 0 {
                    lines.insert(close.end().line);
                }
                collect_token_lines(group.stream(), lines);
            }
            other => {
                let span = other.span();
                if span.start().line > 0 {
                    for line in span.start().line..=span.end().line {
                        lines.insert(line);
                    }
                }
            }
        }
    }
}

fn walk_audited_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths = entries
        .flatten()
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "benches" | "examples" | "lints") {
                continue;
            }
            walk_audited_sources(&path, root, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs")
            || name == "build.rs"
            || CompilerInputs::current().owner(&path).is_some()
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = std::fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}

fn is_standalone_test_file(rel: &Path) -> bool {
    if rel
        .components()
        .any(|component| component.as_os_str() == "tests")
    {
        return true;
    }
    let Some(stem) = rel.file_stem().and_then(|value| value.to_str()) else {
        return false;
    };
    stem == "tests" || stem.ends_with("_test") || stem.ends_with("_tests")
}

fn evaluate_standalone_test_size(rel: &str, current: usize, base: Option<usize>) -> Option<String> {
    if current <= MAX_STANDALONE_TEST_LINES {
        return None;
    }
    if let Some(base_lines) = base
        && base_lines > MAX_STANDALONE_TEST_LINES
        && current <= base_lines
    {
        return None;
    }
    Some(format!(
        "{rel}: standalone test file has {current} lines (max {MAX_STANDALONE_TEST_LINES}; split by topic into tests/<suite>/<topic>.rs)"
    ))
}

fn evaluate_production_file(
    rel: &str,
    current: ProductionFileStats,
    base: Option<ProductionFileStats>,
) -> Vec<String> {
    let mut errors = Vec::new();
    if current.prod_lines > MAX_PRODUCTION_CODE_LINES {
        let allowed = base.is_some_and(|prev| {
            prev.prod_lines > MAX_PRODUCTION_CODE_LINES && current.prod_lines <= prev.prod_lines
        });
        if !allowed {
            errors.push(format!(
                "{rel}: has {} production code token lines (max {MAX_PRODUCTION_CODE_LINES}; split by phase or capability module)",
                current.prod_lines
            ));
        }
    }
    if current.inline_test_lines > MAX_INLINE_TEST_LINES {
        let allowed = base.is_some_and(|prev| {
            prev.inline_test_lines > MAX_INLINE_TEST_LINES
                && current.inline_test_lines <= prev.inline_test_lines
        });
        if !allowed {
            errors.push(format!(
                "{rel}: has {} inline #[cfg(test)] token lines (max {MAX_INLINE_TEST_LINES}; move tests to tests/<topic>.rs or sibling <module>/tests.rs)",
                current.inline_test_lines
            ));
        }
    }
    if current.plugins > MAX_PLUGINS_PER_FILE {
        let allowed = base.is_some_and(|prev| {
            prev.plugins > MAX_PLUGINS_PER_FILE && current.plugins <= prev.plugins
        });
        if !allowed {
            errors.push(format!(
                "{rel}: defines {} `impl Plugin` blocks (max {MAX_PLUGINS_PER_FILE}; place each plugin in its own file)",
                current.plugins
            ));
        }
    }
    errors
}

fn collect_production_file_stats(file: &syn::File) -> ProductionFileStats {
    let mut collector = FileStatsCollector::default();
    for attr in &file.attrs {
        collect_token_lines(attr.to_token_stream(), &mut collector.prod_lines);
    }
    collector.collect_items(&file.items);
    ProductionFileStats {
        prod_lines: collector.prod_lines.len(),
        inline_test_lines: collector.test_lines.len(),
        plugins: collector.plugins,
    }
}

#[derive(Default)]
struct FileStatsCollector {
    prod_lines: BTreeSet<usize>,
    test_lines: BTreeSet<usize>,
    plugins: usize,
}

impl FileStatsCollector {
    fn collect_items(&mut self, items: &[Item]) {
        for item in items {
            if is_test_only_cfg(item_attrs(item)) {
                collect_token_lines(item.to_token_stream(), &mut self.test_lines);
                continue;
            }
            match item {
                Item::Mod(module) => {
                    if let Some((brace, nested)) = &module.content {
                        for attr in &module.attrs {
                            collect_token_lines(attr.to_token_stream(), &mut self.prod_lines);
                        }
                        collect_token_lines(module.vis.to_token_stream(), &mut self.prod_lines);
                        collect_token_lines(
                            module.mod_token.to_token_stream(),
                            &mut self.prod_lines,
                        );
                        collect_token_lines(module.ident.to_token_stream(), &mut self.prod_lines);
                        let open = brace.span.open().start().line;
                        let close = brace.span.close().end().line;
                        if open > 0 {
                            self.prod_lines.insert(open);
                        }
                        if close > 0 {
                            self.prod_lines.insert(close);
                        }
                        self.collect_items(nested);
                    } else {
                        collect_token_lines(item.to_token_stream(), &mut self.prod_lines);
                    }
                }
                Item::Impl(item_impl) => {
                    if is_plugin_impl(item_impl) {
                        self.plugins += 1;
                    }
                    self.collect_impl(item_impl);
                }
                _ => collect_token_lines(item.to_token_stream(), &mut self.prod_lines),
            }
        }
    }

    fn collect_impl(&mut self, item_impl: &ItemImpl) {
        for attr in &item_impl.attrs {
            collect_token_lines(attr.to_token_stream(), &mut self.prod_lines);
        }
        collect_token_lines(item_impl.impl_token.to_token_stream(), &mut self.prod_lines);
        collect_token_lines(item_impl.generics.to_token_stream(), &mut self.prod_lines);
        if let Some((_, path, for_token)) = &item_impl.trait_ {
            collect_token_lines(path.to_token_stream(), &mut self.prod_lines);
            collect_token_lines(for_token.to_token_stream(), &mut self.prod_lines);
        }
        collect_token_lines(item_impl.self_ty.to_token_stream(), &mut self.prod_lines);
        let open = item_impl.brace_token.span.open().start().line;
        let close = item_impl.brace_token.span.close().end().line;
        if open > 0 {
            self.prod_lines.insert(open);
        }
        if close > 0 {
            self.prod_lines.insert(close);
        }
        for member in &item_impl.items {
            if is_test_only_cfg(impl_item_attrs(member)) {
                collect_token_lines(member.to_token_stream(), &mut self.test_lines);
            } else {
                collect_token_lines(member.to_token_stream(), &mut self.prod_lines);
            }
        }
    }
}

fn is_plugin_impl(item_impl: &ItemImpl) -> bool {
    let Some((_, trait_path, _)) = &item_impl.trait_ else {
        return false;
    };
    trait_path
        .segments
        .last()
        .is_some_and(|segment| segment.ident == "Plugin")
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(node) => &node.attrs,
        Item::Enum(node) => &node.attrs,
        Item::ExternCrate(node) => &node.attrs,
        Item::Fn(node) => &node.attrs,
        Item::ForeignMod(node) => &node.attrs,
        Item::Impl(node) => &node.attrs,
        Item::Macro(node) => &node.attrs,
        Item::Mod(node) => &node.attrs,
        Item::Static(node) => &node.attrs,
        Item::Struct(node) => &node.attrs,
        Item::Trait(node) => &node.attrs,
        Item::TraitAlias(node) => &node.attrs,
        Item::Type(node) => &node.attrs,
        Item::Union(node) => &node.attrs,
        Item::Use(node) => &node.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(node) => &node.attrs,
        ImplItem::Fn(node) => &node.attrs,
        ImplItem::Type(node) => &node.attrs,
        ImplItem::Macro(node) => &node.attrs,
        _ => &[],
    }
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
    for attr in attrs {
        if attr.path().is_ident("test") {
            return true;
        }
        if attr.path().is_ident("cfg")
            && let Meta::List(list) = &attr.meta
            && let Ok(inner) =
                Punctuated::<Meta, Token![,]>::parse_terminated.parse2(list.tokens.clone())
            && inner.len() == 1
            && cfg_requires_test(inner.first().unwrap())
        {
            return true;
        }
    }
    false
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
    let Ok(items) = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(list.tokens.clone())
    else {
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
