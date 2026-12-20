use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, BinOp, Block, Expr, ExprCall, ExprIf, ExprMethodCall, File, ImplItem, Item,
    ItemImpl, ItemMod, Meta, PathArguments, Token, UnOp, UseTree,
};

use super::Workspace;

const PLUGIN_BOOTSTRAP_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/plugin_bootstrap.baseline";

#[test]
fn plugins_do_not_add_self_bootstrapping_is_plugin_added_guards() {
    let root = Workspace::current().0;
    let baseline_path = root.join(PLUGIN_BOOTSTRAP_BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path)
        .expect("crates/sdk/vmux_dx/tests/conventions/plugin_bootstrap.baseline must exist");
    let baseline = parse_baseline(&baseline_text).expect("valid plugin_bootstrap.baseline");

    let current = collect_workspace_bootstrap_sites(&root);
    let violations = evaluate_bootstrap_sites(&current, &baseline);

    assert!(
        violations.is_empty(),
        "plugins must not self-bootstrap dependencies via `if !app.is_plugin_added::<T>() {{ app.add_plugins(...); }}`; compose required plugins in PluginGroups and verify dependencies or install optional bridges in Plugin::finish():\n{}",
        violations.join("\n")
    );
}

#[test]
fn plugin_bootstrap_baseline_is_sorted_valid_and_never_grows() {
    let root = Workspace::current().0;
    let baseline_path = root.join(PLUGIN_BOOTSTRAP_BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path)
        .expect("crates/sdk/vmux_dx/tests/conventions/plugin_bootstrap.baseline must exist");
    let current = parse_baseline(&current_text).expect("valid plugin_bootstrap.baseline");

    if let Some(base_text) = load_base_file(&root, PLUGIN_BOOTSTRAP_BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base plugin_bootstrap.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "plugin_bootstrap.baseline is frozen and may only shrink; remove newly added entries:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn plugin_bootstrap_rejects_new_self_bootstrapping_guards() {
    let source = r#"
        use bevy_app::{App, Plugin as BevyPlugin};

        struct DirectPlugin;
        impl Plugin for DirectPlugin {
            fn build(&self, app: &mut App) {
                if !app.is_plugin_added::<FooPlugin>() {
                    app.add_plugins(FooPlugin);
                }
            }
        }

        struct ConditionalPlugin {
            enabled: bool,
        }
        impl bevy_app::Plugin for ConditionalPlugin {
            fn build(&self, app: &mut App) {
                if self.enabled && !app.is_plugin_added::<BarPlugin>() {
                    app.add_plugins(BarPlugin::default());
                }
            }
        }

        struct AliasedPlugin;
        impl BevyPlugin for AliasedPlugin {
            fn build(&self, app: &mut App) {
                if !app.is_plugin_added::<BazPlugin<String>>() {
                    app.add_plugins(BazPlugin::<String>::default());
                }
            }
        }

        struct InvertedElsePlugin;
        impl Plugin for InvertedElsePlugin {
            fn build(&self, app: &mut App) {
                if app.is_plugin_added::<ElsePlugin>() {
                } else {
                    app.add_plugins(ElsePlugin);
                }
            }
        }

        struct FinishBootstrapPlugin;
        impl Plugin for FinishBootstrapPlugin {
            fn build(&self, _app: &mut App) {}
            fn finish(&self, app: &mut App) {
                if !app.is_plugin_added::<LatePlugin>() {
                    app.add_plugins(LatePlugin);
                }
            }
        }
    "#;

    let file = syn::parse_file(source).expect("parse fixture");
    let current = collect_file_bootstrap_sites("crates/demo/src/lib.rs", &file);
    let violations = evaluate_bootstrap_sites(&current, &BTreeSet::new());

    assert_eq!(violations.len(), 5, "unexpected violations: {violations:?}");
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/demo/src/lib.rs|DirectPlugin|FooPlugin"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/demo/src/lib.rs|ConditionalPlugin|BarPlugin"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/demo/src/lib.rs|AliasedPlugin|BazPlugin<String>"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/demo/src/lib.rs|InvertedElsePlugin|ElsePlugin"))
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("crates/demo/src/lib.rs|FinishBootstrapPlugin|LatePlugin"))
    );
}

#[test]
fn plugin_bootstrap_allows_finish_checks_assertions_and_tests() {
    let source = r#"
        struct BridgePlugin;

        impl Plugin for BridgePlugin {
            fn build(&self, app: &mut App) {
                assert!(
                    app.is_plugin_added::<RequiredPlugin>(),
                    "RequiredPlugin must be registered"
                );
                app.add_systems(Update, core_system);
            }

            fn finish(&self, app: &mut App) {
                assert!(app.is_plugin_added::<RequiredPlugin>());
                if app.is_plugin_added::<OptionalPlugin>() {
                    app.add_systems(Update, optional_bridge);
                    app.add_plugins(OptionalBridgePlugin);
                }
                if !app.is_plugin_added::<OtherOptionalPlugin>() {
                    return;
                }
                app.add_systems(Update, other_bridge);
            }
        }

        #[cfg(test)]
        mod tests {
            struct TestOnlyPlugin;

            impl Plugin for TestOnlyPlugin {
                fn build(&self, app: &mut App) {
                    if !app.is_plugin_added::<FooPlugin>() {
                        app.add_plugins(FooPlugin);
                    }
                }
            }
        }

        #[cfg(test)]
        impl Plugin for AnotherTestPlugin {
            fn build(&self, app: &mut App) {
                if !app.is_plugin_added::<BarPlugin>() {
                    app.add_plugins(BarPlugin);
                }
            }
        }
    "#;

    let file = syn::parse_file(source).expect("parse fixture");
    let current = collect_file_bootstrap_sites("crates/demo/src/bridge.rs", &file);
    assert!(
        current.is_empty(),
        "legitimate finish() checks, assertions, and #[cfg(test)] blocks must pass: {current:?}"
    );
}

#[test]
fn plugin_bootstrap_ratchet_allows_deletions_and_rejects_growth() {
    let baseline = parse_baseline(
        "crates/a/src/lib.rs|AlphaPlugin|TimePlugin\ncrates/b/src/lib.rs|BetaPlugin|JobsPlugin\n",
    )
    .expect("valid baseline");

    let shrunk_current = BTreeMap::from([(
        "crates/a/src/lib.rs|AlphaPlugin|TimePlugin".to_string(),
        1usize,
    )]);
    assert!(evaluate_bootstrap_sites(&shrunk_current, &baseline).is_empty());

    let duplicate_current = BTreeMap::from([(
        "crates/a/src/lib.rs|AlphaPlugin|TimePlugin".to_string(),
        2usize,
    )]);
    assert_eq!(
        evaluate_bootstrap_sites(&duplicate_current, &baseline).len(),
        1
    );

    let shrunk_baseline =
        parse_baseline("crates/a/src/lib.rs|AlphaPlugin|TimePlugin\n").expect("valid baseline");
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/a/src/lib.rs|AlphaPlugin|TimePlugin\ncrates/b/src/lib.rs|BetaPlugin|JobsPlugin\ncrates/c/src/lib.rs|GammaPlugin|FooPlugin\n",
    )
    .expect("valid baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline),
        vec!["crates/c/src/lib.rs|GammaPlugin|FooPlugin".to_string()]
    );

    assert!(parse_baseline("crates/b/src/lib.rs|B|T\ncrates/a/src/lib.rs|A|T\n").is_err());
    assert!(parse_baseline("crates/a/src/lib.rs|A|T\ncrates/a/src/lib.rs|A|T\n").is_err());
    assert!(parse_baseline("crates/a/src/lib.rs|OnlyTwoFields\n").is_err());
}

fn collect_workspace_bootstrap_sites(root: &Path) -> BTreeMap<String, usize> {
    let crates_dir = root.join("crates");
    let mut sites = BTreeMap::new();
    walk_production_sources(&crates_dir, root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let file_sites = collect_file_bootstrap_sites(&rel, &file);
        for (key, count) in file_sites {
            *sites.entry(key).or_insert(0) += count;
        }
    });
    sites
}

fn collect_file_bootstrap_sites(rel_path: &str, file: &File) -> BTreeMap<String, usize> {
    let mut sites = BTreeMap::new();
    let mut plugin_traits = BTreeSet::from(["Plugin".to_string()]);
    collect_module_bootstrap_sites(rel_path, &file.items, &mut plugin_traits, &mut sites);
    sites
}

fn collect_module_bootstrap_sites(
    rel_path: &str,
    items: &[Item],
    parent_plugin_traits: &mut BTreeSet<String>,
    sites: &mut BTreeMap<String, usize>,
) {
    let mut plugin_traits = parent_plugin_traits.clone();
    for item in items {
        if let Item::Use(item_use) = item
            && !is_test_only_cfg(&item_use.attrs)
        {
            collect_plugin_aliases(&item_use.tree, &mut plugin_traits);
        }
    }

    for item in items {
        match item {
            Item::Impl(item_impl) if !is_test_only_cfg(&item_impl.attrs) => {
                collect_impl_bootstrap_sites(rel_path, item_impl, &plugin_traits, sites);
            }
            Item::Mod(ItemMod {
                attrs,
                content: Some((_, nested)),
                ..
            }) if !is_test_only_cfg(attrs) => {
                collect_module_bootstrap_sites(rel_path, nested, &mut plugin_traits, sites);
            }
            _ => {}
        }
    }
}

fn collect_plugin_aliases(tree: &UseTree, aliases: &mut BTreeSet<String>) {
    match tree {
        UseTree::Path(path) => collect_plugin_aliases(&path.tree, aliases),
        UseTree::Group(group) => {
            for item in &group.items {
                collect_plugin_aliases(item, aliases);
            }
        }
        UseTree::Rename(rename) => {
            if rename.ident == "Plugin" {
                aliases.insert(rename.rename.to_string());
            }
        }
        UseTree::Name(_) | UseTree::Glob(_) => {}
    }
}

fn collect_impl_bootstrap_sites(
    rel_path: &str,
    item_impl: &ItemImpl,
    plugin_traits: &BTreeSet<String>,
    sites: &mut BTreeMap<String, usize>,
) {
    let Some((_, trait_path, _)) = &item_impl.trait_ else {
        return;
    };
    let Some(last_segment) = trait_path.segments.last() else {
        return;
    };
    if !plugin_traits.contains(&last_segment.ident.to_string()) {
        return;
    }

    let plugin_name = normalize_tokens(&item_impl.self_ty);
    for member in &item_impl.items {
        let ImplItem::Fn(method) = member else {
            continue;
        };
        if is_test_only_cfg(&method.attrs) {
            continue;
        }
        let mut visitor = BootstrapGuardVisitor {
            targets: Vec::new(),
        };
        visitor.visit_block(&method.block);
        for target in visitor.targets {
            let key = format!("{rel_path}|{plugin_name}|{target}");
            *sites.entry(key).or_insert(0) += 1;
        }
    }
}

struct BootstrapGuardVisitor {
    targets: Vec<String>,
}

impl<'ast> Visit<'ast> for BootstrapGuardVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_test_only_cfg(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_expr_if(&mut self, expr_if: &'ast ExprIf) {
        if is_test_only_cfg(&expr_if.attrs) {
            return;
        }
        let mut negated_targets = Vec::new();
        collect_negated_plugin_checks(&expr_if.cond, &mut negated_targets);
        if !negated_targets.is_empty() && block_calls_add_plugins(&expr_if.then_branch) {
            self.targets.extend(negated_targets);
        } else if let Some((_, else_expr)) = &expr_if.else_branch
            && let Expr::Block(else_block) = else_expr.as_ref()
            && block_calls_add_plugins(&else_block.block)
        {
            let mut positive_targets = Vec::new();
            collect_positive_plugin_checks(&expr_if.cond, &mut positive_targets);
            self.targets.extend(positive_targets);
        }
        visit::visit_expr_if(self, expr_if);
    }
}

fn collect_negated_plugin_checks(expr: &Expr, targets: &mut Vec<String>) {
    match expr {
        Expr::Paren(paren) => collect_negated_plugin_checks(&paren.expr, targets),
        Expr::Group(group) => collect_negated_plugin_checks(&group.expr, targets),
        Expr::Unary(unary) if matches!(unary.op, UnOp::Not(_)) => {
            if let Some(target) = extract_is_plugin_added_target(&unary.expr) {
                targets.push(target);
            }
        }
        Expr::Binary(binary) if matches!(binary.op, BinOp::And(_) | BinOp::Or(_)) => {
            collect_negated_plugin_checks(&binary.left, targets);
            collect_negated_plugin_checks(&binary.right, targets);
        }
        _ => {}
    }
}

fn collect_positive_plugin_checks(expr: &Expr, targets: &mut Vec<String>) {
    match expr {
        Expr::Paren(paren) => collect_positive_plugin_checks(&paren.expr, targets),
        Expr::Group(group) => collect_positive_plugin_checks(&group.expr, targets),
        Expr::Binary(binary) if matches!(binary.op, BinOp::And(_) | BinOp::Or(_)) => {
            collect_positive_plugin_checks(&binary.left, targets);
            collect_positive_plugin_checks(&binary.right, targets);
        }
        _ => {
            if let Some(target) = extract_is_plugin_added_target(expr) {
                targets.push(target);
            }
        }
    }
}

fn extract_is_plugin_added_target(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Paren(paren) => extract_is_plugin_added_target(&paren.expr),
        Expr::Group(group) => extract_is_plugin_added_target(&group.expr),
        Expr::MethodCall(call) if call.method == "is_plugin_added" => {
            let target = call
                .turbofish
                .as_ref()
                .map(|tf| normalize_tokens(&tf.args))
                .unwrap_or_else(|| "<inferred>".to_string());
            Some(target)
        }
        Expr::Call(call) => {
            let Expr::Path(func_path) = call.func.as_ref() else {
                return None;
            };
            let last = func_path.path.segments.last()?;
            if last.ident != "is_plugin_added" {
                return None;
            }
            let target = match &last.arguments {
                PathArguments::AngleBracketed(args) => normalize_tokens(&args.args),
                _ => "<inferred>".to_string(),
            };
            Some(target)
        }
        _ => None,
    }
}

fn block_calls_add_plugins(block: &Block) -> bool {
    let mut finder = AddPluginsFinder { found: false };
    finder.visit_block(block);
    finder.found
}

struct AddPluginsFinder {
    found: bool,
}

impl<'ast> Visit<'ast> for AddPluginsFinder {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if !is_test_only_cfg(&node.attrs) {
            visit::visit_item_mod(self, node);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == "add_plugins" {
            self.found = true;
            return;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(func_path) = call.func.as_ref()
            && func_path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "add_plugins")
        {
            self.found = true;
            return;
        }
        visit::visit_expr_call(self, call);
    }
}

fn evaluate_bootstrap_sites(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeSet<String>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = usize::from(baseline.contains(key));
        if count > allowed {
            violations.push(format!("{key} (found {count}, baseline allows {allowed})"));
        }
    }
    violations
}

fn evaluate_baseline_growth(current: &BTreeSet<String>, base: &BTreeSet<String>) -> Vec<String> {
    current.difference(base).cloned().collect()
}

fn parse_baseline(content: &str) -> Result<BTreeSet<String>, String> {
    let mut entries = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts.iter().any(|part| part.is_empty()) {
            return Err(format!(
                "line {}: invalid plugin_bootstrap.baseline entry `{line}` (expected `<path>|<Plugin>|<Target>`)",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: plugin_bootstrap.baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        entries.insert(line.to_string());
    }
    Ok(entries)
}

fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
    let output = Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
}

fn resolve_base_ref(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"))
}

fn normalize_tokens(tokens: &impl ToTokens) -> String {
    tokens.to_token_stream().to_string().replace(' ', "")
}

fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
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
        items.iter().any(meta_is_test_only)
    })
}

fn meta_is_test_only(meta: &Meta) -> bool {
    if meta.path().is_ident("test") {
        return true;
    }
    let Meta::List(list) = meta else {
        return false;
    };
    if !list.path.is_ident("all") {
        return false;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    items.iter().any(meta_is_test_only)
}

fn walk_production_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(
                name,
                "target" | "tests" | "examples" | "benches" | "patches" | "lints"
            ) {
                continue;
            }
            walk_production_sources(&path, root, visit_file);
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
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if let Ok(source) = fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}
