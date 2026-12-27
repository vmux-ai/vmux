use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Block, Expr, ExprCall, FieldValue, File, ImplItem, Item, ItemMod, Macro, Meta,
    Stmt, Token, TraitItem, UseTree,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/env_var.baseline";

#[test]
fn production_sources_do_not_add_or_retain_stale_env_var_calls() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let baseline = parse_baseline(&baseline_text).expect("valid env_var.baseline");
    let current = collect_workspace_env_var_calls(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "production sources must not add new scattered `std::env::var*` / `env::var*` calls or retain stale entries in {BASELINE_REL_PATH} (VMX-1006); centralize environment reads into startup ECS config Resources:\n{}",
        violations.join("\n")
    );
}

#[test]
fn env_var_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let current = parse_baseline(&current_text).expect("valid env_var.baseline");

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base env_var.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn env_var_detects_qualified_and_macro_calls_and_ignores_tests_and_methods() {
    let source = r#"
        use std::env;
        use std::env as sys_env;
        fn read_all() {
            let _ = std::env::var("A");
            let _ = ::std::env::var_os("B");
            let _ = std::env::vars();
            let _ = std::env::vars_os();
            let _ = env::var("C");
            let _ = env::var_os("D");
            let _ = env::vars();
            let _ = env::vars_os();
            let _ = sys_env::var("E");
            let _ = matches!(std::env::var("F").ok().as_deref(), Some("1"));
            let _ = format!("std::env::var(\"LITERAL_IGNORED\")");
        }
        struct Config;
        impl Config {
            fn var(&self, _k: &str) -> Option<String> { None }
            fn var_os(&self, _k: &str) -> Option<String> { None }
        }
        fn ignore_methods(cfg: &Config) {
            let _ = cfg.var("A");
            let _ = cfg.var_os("B");
        }
        #[cfg(test)]
        fn cfg_test_fn() { let _ = std::env::var("TEST_ONLY"); }
        #[test]
        fn unit_test_fn() { let _ = env::var_os("UNIT_TEST"); }
        #[cfg(test)]
        mod tests {
            use std::env::var;
            fn in_test_mod() {
                let _ = var("IN_TEST_MOD");
                let _ = std::env::var("IN_TEST_MOD_2");
            }
        }
    "#;
    let parsed = syn::parse_file(source).expect("parse qualified fixture");
    assert_eq!(count_env_var_calls(&parsed), 10);

    let test_only = syn::parse_file(
        "#![cfg(test)]\nfn whole_file_test() { let _ = std::env::var(\"WHOLE_FILE_TEST\"); }",
    )
    .expect("parse test-only file");
    assert_eq!(count_env_var_calls(&test_only), 0);
}

#[test]
fn env_var_tracks_bare_imports_globs_and_shadowing_without_false_positives() {
    let imported = syn::parse_file(
        r#"
        use std::env::{var, var_os as read_os, vars, vars_os};
        fn bare_reads() {
            let _ = var("FOO");
            let _ = read_os("BAR");
            let _ = vars();
            let _ = vars_os();
        }
        mod child {
            use super::var;
            fn child_read() { let _ = var("CHILD"); }
        }
        mod unrelated {
            fn var(_k: &str) {}
            fn unrelated_call() { var("LOCAL"); }
        }
        "#,
    )
    .expect("parse imported fixture");
    assert_eq!(count_env_var_calls(&imported), 5);

    let glob_and_shadow = syn::parse_file(
        r#"
        use std::env::*;
        fn glob_reads() {
            let _ = var("GLOB_A");
            let _ = var_os("GLOB_B");
        }
        mod shadowed_env {
            use other_crate::env;
            fn read_other() { let _ = env::var("NOT_STD"); }
        }
        "#,
    )
    .expect("parse glob and shadow fixture");
    assert_eq!(count_env_var_calls(&glob_and_shadow), 2);

    let clean = syn::parse_file(
        r#"
        fn var(_k: &str) -> Option<String> { None }
        fn clean_reads() {
            let _ = var("NOT_IMPORTED");
            let _ = other::var("OTHER");
            let _ = other::env::var("OTHER_ENV");
            let _ = env::current_dir();
            let _ = std::env::args();
        }
        "#,
    )
    .expect("parse clean fixture");
    assert_eq!(count_env_var_calls(&clean), 0);
}

#[test]
fn env_var_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink_and_promotion() {
    let baseline =
        parse_baseline("crates/product/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n")
            .expect("valid baseline");
    assert!(evaluate_source_ratchet(&baseline, &baseline).is_empty());

    let grown = BTreeMap::from([
        ("crates/product/vmux_a/src/f.rs".to_string(), 3),
        ("crates/sdk/vmux_b/src/g.rs".to_string(), 1),
        ("crates/sdk/vmux_c/src/h.rs".to_string(), 1),
    ]);
    let grown_violations = evaluate_source_ratchet(&grown, &baseline);
    assert_eq!(grown_violations.len(), 2);
    assert!(grown_violations[0].contains("crates/product/vmux_a/src/f.rs"));
    assert!(grown_violations[1].contains("baseline allows 0"));

    let shrunk_source = BTreeMap::from([("crates/product/vmux_a/src/f.rs".to_string(), 1)]);
    let stale_violations = evaluate_source_ratchet(&shrunk_source, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(stale_violations.iter().all(|v| v.contains("stale")));

    let shrunk_baseline =
        parse_baseline("crates/product/vmux_a/src/f.rs|1\n").expect("valid shrunk baseline");
    assert!(evaluate_source_ratchet(&shrunk_source, &shrunk_baseline).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/product/vmux_a/src/f.rs|3\ncrates/sdk/vmux_b/src/g.rs|1\ncrates/sdk/vmux_c/src/h.rs|1\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    let promoted = parse_baseline("crates/sdk/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n")
        .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &baseline).is_empty());

    let promoted_grown =
        parse_baseline("crates/sdk/vmux_a/src/f.rs|3\ncrates/sdk/vmux_b/src/g.rs|1\n")
            .expect("valid promoted grown");
    assert_eq!(
        evaluate_baseline_growth(&promoted_grown, &baseline).len(),
        1
    );

    let promoted_duplicated = parse_baseline(
        "crates/product/vmux_a/src/f.rs|2\ncrates/sdk/vmux_a/src/f.rs|2\ncrates/sdk/vmux_b/src/g.rs|1\n",
    )
    .expect("valid promoted duplicated");
    assert_eq!(
        evaluate_baseline_growth(&promoted_duplicated, &baseline).len(),
        1
    );

    assert!(
        parse_baseline("crates/sdk/vmux_b/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(
        parse_baseline("crates/sdk/vmux_a/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|0\n").is_err());
    assert!(parse_baseline("website/src/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs\n").is_err());
}

fn collect_workspace_env_var_calls(root: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let count = count_env_var_calls(&file);
        if count > 0 {
            counts.insert(rel_path.to_string_lossy().replace('\\', "/"), count);
        }
    });
    counts
}

fn count_env_var_calls(file: &File) -> usize {
    let mut visitor = EnvVarVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Clone, Default)]
struct EnvImports {
    env_modules: BTreeSet<String>,
    shadowed_env_module: bool,
    env_fns: BTreeSet<String>,
}

#[derive(Default)]
struct EnvVarVisitor {
    scopes: Vec<EnvImports>,
    count: usize,
}

impl EnvVarVisitor {
    fn current_scope(&self) -> Option<&EnvImports> {
        self.scopes.last()
    }
}

impl<'ast> Visit<'ast> for EnvVarVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if is_test_only_cfg(&file.attrs) {
            return;
        }
        self.scopes.push(collect_module_imports(&file.items, None));
        visit::visit_file(self, file);
        self.scopes.pop();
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
        if let Some((_, items)) = &module.content {
            let scope = collect_module_imports(items, self.current_scope());
            self.scopes.push(scope);
            visit::visit_item_mod(self, module);
            self.scopes.pop();
        }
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

    fn visit_block(&mut self, block: &'ast Block) {
        let has_local_use = block.stmts.iter().any(|stmt| {
            matches!(stmt, Stmt::Item(Item::Use(item_use)) if !is_test_only_cfg(&item_use.attrs))
        });
        if has_local_use {
            let mut scope = self.current_scope().cloned().unwrap_or_default();
            let parent = self.current_scope();
            for stmt in &block.stmts {
                if let Stmt::Item(Item::Use(item_use)) = stmt
                    && !is_test_only_cfg(&item_use.attrs)
                {
                    let mut prefix = Vec::new();
                    collect_use_tree(&mut prefix, &item_use.tree, &mut scope, parent);
                }
            }
            self.scopes.push(scope);
            visit::visit_block(self, block);
            self.scopes.pop();
        } else {
            visit::visit_block(self, block);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let attrs = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => expr_attrs(expr),
            Stmt::Item(_) => &[],
        };
        if !is_test_only_cfg(attrs) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if !is_test_only_cfg(expr_attrs(expr)) {
            visit::visit_expr(self, expr);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Some(scope) = self.current_scope()
            && is_env_var_call(call, scope)
        {
            self.count += 1;
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if let Some(scope) = self.current_scope() {
            self.count += count_env_var_calls_in_tokens(mac.tokens.clone(), scope);
        }
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        if !is_test_only_cfg(&field.attrs) {
            visit::visit_field_value(self, field);
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !is_test_only_cfg(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
    }
}

fn collect_module_imports(items: &[Item], parent: Option<&EnvImports>) -> EnvImports {
    let mut scope = EnvImports::default();
    for item in items {
        if let Item::Use(item_use) = item
            && !is_test_only_cfg(&item_use.attrs)
        {
            let mut prefix = Vec::new();
            collect_use_tree(&mut prefix, &item_use.tree, &mut scope, parent);
        }
    }
    for item in items {
        match item {
            Item::Fn(item_fn) if !is_test_only_cfg(&item_fn.attrs) => {
                scope.env_fns.remove(&item_fn.sig.ident.to_string());
            }
            Item::Mod(item_mod)
                if !is_test_only_cfg(&item_mod.attrs) && item_mod.ident == "env" =>
            {
                scope.env_modules.remove("env");
                scope.shadowed_env_module = true;
            }
            _ => {}
        }
    }
    scope
}

fn collect_use_tree(
    prefix: &mut Vec<String>,
    tree: &UseTree,
    scope: &mut EnvImports,
    parent: Option<&EnvImports>,
) {
    match tree {
        UseTree::Path(use_path) => {
            prefix.push(use_path.ident.to_string());
            collect_use_tree(prefix, &use_path.tree, scope, parent);
            prefix.pop();
        }
        UseTree::Group(use_group) => {
            for item in &use_group.items {
                collect_use_tree(prefix, item, scope, parent);
            }
        }
        UseTree::Name(use_name) => {
            record_use_binding(prefix, &use_name.ident.to_string(), None, scope, parent);
        }
        UseTree::Rename(use_rename) => {
            let alias = use_rename.rename.to_string();
            if alias != "_" {
                record_use_binding(
                    prefix,
                    &use_rename.ident.to_string(),
                    Some(&alias),
                    scope,
                    parent,
                );
            }
        }
        UseTree::Glob(_) => match prefix.as_slice() {
            [root, module] if root == "std" && module == "env" => {
                scope
                    .env_fns
                    .extend(["var", "var_os", "vars", "vars_os"].map(str::to_string));
            }
            [root] if root == "std" => {
                scope.env_modules.insert("env".to_string());
                scope.shadowed_env_module = false;
            }
            [root] if root == "super" => {
                if let Some(parent) = parent {
                    scope.env_modules.extend(parent.env_modules.iter().cloned());
                    scope.env_fns.extend(parent.env_fns.iter().cloned());
                    if parent.shadowed_env_module && !scope.env_modules.contains("env") {
                        scope.shadowed_env_module = true;
                    }
                }
            }
            _ => {}
        },
    }
}

fn record_use_binding(
    prefix: &[String],
    orig: &str,
    alias: Option<&str>,
    scope: &mut EnvImports,
    parent: Option<&EnvImports>,
) {
    let bound = alias.unwrap_or(orig);
    match prefix {
        [root] if root == "std" && orig == "env" => {
            insert_env_module(scope, bound);
        }
        [root, module] if root == "std" && module == "env" => {
            if orig == "self" {
                insert_env_module(scope, alias.unwrap_or("env"));
            } else if is_env_var_fn(orig) {
                scope.env_fns.insert(bound.to_string());
            }
        }
        [root] if root == "super" => {
            if let Some(parent) = parent {
                if parent.env_modules.contains(orig) {
                    insert_env_module(scope, bound);
                }
                if parent.env_fns.contains(orig) {
                    scope.env_fns.insert(bound.to_string());
                }
            }
        }
        _ => {
            if bound == "env" && !scope.env_modules.contains("env") {
                scope.shadowed_env_module = true;
            }
        }
    }
}

fn insert_env_module(scope: &mut EnvImports, name: &str) {
    scope.env_modules.insert(name.to_string());
    if name == "env" {
        scope.shadowed_env_module = false;
    }
}

fn is_env_var_call(call: &ExprCall, scope: &EnvImports) -> bool {
    let Expr::Path(expr_path) = unwrap_expr(&call.func) else {
        return false;
    };
    if expr_path.qself.is_some() {
        return false;
    }
    let segments: Vec<String> = expr_path
        .path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    is_env_var_path(&segments, expr_path.path.leading_colon.is_some(), scope)
}

fn count_env_var_calls_in_tokens(tokens: TokenStream, scope: &EnvImports) -> usize {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut count = 0;
    for (index, tree) in trees.iter().enumerate() {
        if let TokenTree::Group(group) = tree {
            count += count_env_var_calls_in_tokens(group.stream(), scope);
            continue;
        }
        let TokenTree::Ident(first_ident) = tree else {
            continue;
        };
        if index > 0 && is_punct_at(&trees, index - 1, '.') {
            continue;
        }
        let has_leading_colon = index >= 2 && is_double_colon_at(&trees, index - 2);
        if has_leading_colon && index >= 3 && is_path_predecessor(&trees[index - 3]) {
            continue;
        }
        let mut segments = vec![first_ident.to_string()];
        let mut cursor = index + 1;
        while is_double_colon_at(&trees, cursor) {
            match trees.get(cursor + 2) {
                Some(TokenTree::Ident(next_ident)) => {
                    segments.push(next_ident.to_string());
                    cursor += 3;
                }
                Some(TokenTree::Punct(punct)) if punct.as_char() == '<' => {
                    let Some(after) = skip_angle_generics(&trees, cursor + 2) else {
                        break;
                    };
                    cursor = after;
                    break;
                }
                _ => break,
            }
        }
        if matches!(
            trees.get(cursor),
            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis
        ) && is_env_var_path(&segments, has_leading_colon, scope)
        {
            count += 1;
        }
    }
    count
}

pub(super) fn is_punct_at(trees: &[TokenTree], index: usize, ch: char) -> bool {
    matches!(trees.get(index), Some(TokenTree::Punct(punct)) if punct.as_char() == ch)
}

pub(super) fn is_double_colon_at(trees: &[TokenTree], start: usize) -> bool {
    matches!(
        (trees.get(start), trees.get(start + 1)),
        (Some(TokenTree::Punct(first)), Some(TokenTree::Punct(second)))
            if first.as_char() == ':'
                && first.spacing() == Spacing::Joint
                && second.as_char() == ':'
    )
}

pub(super) fn is_path_predecessor(tree: &TokenTree) -> bool {
    matches!(tree, TokenTree::Ident(_))
        || matches!(tree, TokenTree::Punct(punct) if punct.as_char() == '>')
}

pub(super) fn skip_angle_generics(trees: &[TokenTree], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, tree) in trees[start..].iter().enumerate() {
        if let TokenTree::Punct(punct) = tree {
            match punct.as_char() {
                '<' => depth += 1,
                '>' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(start + offset + 1);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn is_env_var_path(segments: &[String], leading_colon: bool, scope: &EnvImports) -> bool {
    match segments {
        [root, module, func] => root == "std" && module == "env" && is_env_var_fn(func),
        [module, func] if !leading_colon => {
            is_env_var_fn(func)
                && (scope.env_modules.contains(module.as_str())
                    || (module == "env" && !scope.shadowed_env_module))
        }
        [func] if !leading_colon => scope.env_fns.contains(func.as_str()),
        _ => false,
    }
}

pub(super) fn unwrap_expr(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Group(group) => expr = &group.expr,
            Expr::Paren(paren) => expr = &paren.expr,
            _ => return expr,
        }
    }
}

fn is_env_var_fn(name: &str) -> bool {
    matches!(name, "var" | "var_os" | "vars" | "vars_os")
}

fn evaluate_source_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let allowed = baseline.get(rel).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{rel}: found {count} production `std::env::var*` call(s), baseline allows {allowed}"
            ));
        }
    }
    for (rel, &allowed) in baseline {
        let actual = current.get(rel).copied().unwrap_or(0);
        if actual < allowed {
            if actual == 0 {
                violations.push(format!(
                    "{rel}: stale baseline entry (baseline allows {allowed}, source has 0); remove from {BASELINE_REL_PATH}"
                ));
            } else {
                violations.push(format!(
                    "{rel}: stale baseline count (baseline allows {allowed}, source has {actual}); ratchet down to {actual} in {BASELINE_REL_PATH}"
                ));
            }
        }
    }
    violations
}

pub(super) fn evaluate_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        match lookup_base_entry(rel, current, base) {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(base_count) if count > base_count => violations.push(format!(
                "{rel}: baseline count increased from {base_count} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn lookup_base_entry(
    key: &str,
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Option<usize> {
    if let Some(&count) = base.get(key) {
        return Some(count);
    }
    if let Some(rest) = key.strip_prefix("crates/sdk/") {
        for old_prefix in ["crates/product/", "crates/product/feature/"] {
            let old_key = format!("{old_prefix}{rest}");
            if !current.contains_key(&old_key)
                && let Some(&count) = base.get(&old_key)
            {
                return Some(count);
            }
        }
    }
    if let Some(rest) = key.strip_prefix("crates/product/app/") {
        let old_key = format!("crates/product/{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    None
}

pub(super) fn parse_baseline(content: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line_no = index + 1;
        let Some((path, count_str)) = line.split_once('|') else {
            return Err(format!("line {line_no}: invalid baseline entry `{line}`"));
        };
        if path.is_empty()
            || !path.starts_with("crates/")
            || !path.ends_with(".rs")
            || count_str.contains('|')
        {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<crates/.../*.rs>|<count>`)"
            ));
        }
        let count: usize = count_str
            .parse()
            .map_err(|_| format!("line {line_no}: invalid count `{count_str}` in `{line}`"))?;
        if count == 0 {
            return Err(format!("line {line_no}: count must be > 0 for `{path}`"));
        }
        if let Some(prev) = previous
            && path <= prev
        {
            return Err(format!(
                "line {line_no}: baseline must be strictly sorted (`{path}` after `{prev}`)"
            ));
        }
        previous = Some(path);
        entries.insert(path.to_string(), count);
    }
    Ok(entries)
}

pub(super) fn load_base_file(root: &Path, rel: &str) -> Option<String> {
    let base_ref = resolve_base_ref(root);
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

pub(super) fn item_attrs(item: &Item) -> &[Attribute] {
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

pub(super) fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(node) => &node.attrs,
        ImplItem::Fn(node) => &node.attrs,
        ImplItem::Type(node) => &node.attrs,
        ImplItem::Macro(node) => &node.attrs,
        _ => &[],
    }
}

pub(super) fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(node) => &node.attrs,
        TraitItem::Fn(node) => &node.attrs,
        TraitItem::Type(node) => &node.attrs,
        TraitItem::Macro(node) => &node.attrs,
        _ => &[],
    }
}

pub(super) fn expr_attrs(expr: &Expr) -> &[Attribute] {
    match expr {
        Expr::Array(node) => &node.attrs,
        Expr::Assign(node) => &node.attrs,
        Expr::Async(node) => &node.attrs,
        Expr::Await(node) => &node.attrs,
        Expr::Binary(node) => &node.attrs,
        Expr::Block(node) => &node.attrs,
        Expr::Break(node) => &node.attrs,
        Expr::Call(node) => &node.attrs,
        Expr::Cast(node) => &node.attrs,
        Expr::Closure(node) => &node.attrs,
        Expr::Const(node) => &node.attrs,
        Expr::Continue(node) => &node.attrs,
        Expr::Field(node) => &node.attrs,
        Expr::ForLoop(node) => &node.attrs,
        Expr::Group(node) => &node.attrs,
        Expr::If(node) => &node.attrs,
        Expr::Index(node) => &node.attrs,
        Expr::Let(node) => &node.attrs,
        Expr::Lit(node) => &node.attrs,
        Expr::Loop(node) => &node.attrs,
        Expr::Macro(node) => &node.attrs,
        Expr::Match(node) => &node.attrs,
        Expr::MethodCall(node) => &node.attrs,
        Expr::Paren(node) => &node.attrs,
        Expr::Path(node) => &node.attrs,
        Expr::Range(node) => &node.attrs,
        Expr::Reference(node) => &node.attrs,
        Expr::Repeat(node) => &node.attrs,
        Expr::Return(node) => &node.attrs,
        Expr::Struct(node) => &node.attrs,
        Expr::Try(node) => &node.attrs,
        Expr::TryBlock(node) => &node.attrs,
        Expr::Tuple(node) => &node.attrs,
        Expr::Unary(node) => &node.attrs,
        Expr::Unsafe(node) => &node.attrs,
        Expr::While(node) => &node.attrs,
        Expr::Yield(node) => &node.attrs,
        _ => &[],
    }
}

pub(super) fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
}

pub(super) fn is_test_only_cfg(attrs: &[Attribute]) -> bool {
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
    if list.path.is_ident("not") {
        return false;
    }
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

pub(super) fn walk_production_sources(
    dir: &Path,
    root: &Path,
    visit_file: &mut impl FnMut(&Path, &str),
) {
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
