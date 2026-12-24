use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprMethodCall, FieldValue, File, ImplItem, Item, Macro, Meta, Stmt,
    Token, TraitItem,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/sdk_unwrap_used.baseline";

#[test]
fn sdk_production_sources_do_not_add_or_retain_stale_unwrap_calls() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let baseline = parse_baseline(&baseline_text).expect("valid sdk_unwrap_used.baseline");
    let current = collect_sdk_unwrap_calls(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "SDK production sources in crates/sdk/*/src/ (excluding crates/sdk/vmux_test/) must not add new `.unwrap()` calls or retain stale entries in {BASELINE_REL_PATH} (VMX-1013); propagate errors or handle None explicitly:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sdk_unwrap_used_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let current = parse_baseline(&current_text).expect("valid sdk_unwrap_used.baseline");

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base sdk_unwrap_used.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn sdk_unwrap_used_detects_method_and_macro_unwraps_and_ignores_tests_and_safe_variants() {
    let source = r#"
        fn production(opt: Option<Option<usize>>, res: Result<usize, ()>) -> usize {
            let a = opt.unwrap().unwrap();
            let b = res.unwrap();
            let c = format!("{}", Some(1).unwrap());
            let _ = stringify!(foo.unwrap());
            let _ = "literal.unwrap()";
            let _ = opt.unwrap_or_default();
            let _ = res.unwrap_or(0);
            let _ = res.unwrap_or_else(|_| 0);
            let _ = res.expect("explicit reason");
            #[cfg(test)]
            let _ = Some(9).unwrap();
            let _ = c;
            a + b
        }

        struct Custom;
        impl Custom {
            fn unwrap(&self, _arg: usize) -> usize {
                0
            }
        }

        fn custom_with_arg(c: &Custom) -> usize {
            c.unwrap(1)
        }

        #[cfg(test)]
        fn cfg_test_fn() {
            let _ = Some(1).unwrap();
        }

        #[test]
        fn unit_test_fn() {
            let _ = Some(1).unwrap();
        }

        #[cfg(test)]
        mod tests {
            fn helper() {
                let _ = Some(1).unwrap();
            }
        }
    "#;
    let parsed = syn::parse_file(source).expect("parse fixture");
    assert_eq!(count_unwrap_calls(&parsed), 4);

    let test_only = syn::parse_file("#![cfg(test)]\nfn only_test() { let _ = Some(1).unwrap(); }")
        .expect("parse test-only file");
    assert_eq!(count_unwrap_calls(&test_only), 0);

    let clean = syn::parse_file(
        r#"
        fn safe(opt: Option<usize>, res: Result<usize, &'static str>) -> Result<usize, &'static str> {
            let value = opt.ok_or("missing")?;
            Ok(value + res?)
        }
        "#,
    )
    .expect("parse clean file");
    assert_eq!(count_unwrap_calls(&clean), 0);
}

#[test]
fn sdk_unwrap_used_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink() {
    let baseline = parse_baseline(
        "# header comment\n\
         \n\
         crates/sdk/vmux_a/src/f.rs|2\n\
         crates/sdk/vmux_b/src/g.rs|1\n",
    )
    .expect("valid baseline");

    assert!(evaluate_source_ratchet(&baseline, &baseline).is_empty());

    let grown = BTreeMap::from([
        ("crates/sdk/vmux_a/src/f.rs".to_string(), 3),
        ("crates/sdk/vmux_b/src/g.rs".to_string(), 1),
        ("crates/sdk/vmux_c/src/h.rs".to_string(), 1),
    ]);
    let grown_violations = evaluate_source_ratchet(&grown, &baseline);
    assert_eq!(grown_violations.len(), 2);
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_a/src/f.rs") && v.contains("3"))
    );
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_c/src/h.rs") && v.contains("baseline allows 0"))
    );

    let shrunk_source = BTreeMap::from([("crates/sdk/vmux_a/src/f.rs".to_string(), 1)]);
    let stale_violations = evaluate_source_ratchet(&shrunk_source, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_a/src/f.rs") && v.contains("stale"))
    );
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_b/src/g.rs") && v.contains("stale"))
    );

    let shrunk_baseline =
        parse_baseline("crates/sdk/vmux_a/src/f.rs|1\n").expect("valid shrunk baseline");
    assert!(evaluate_source_ratchet(&shrunk_source, &shrunk_baseline).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/sdk/vmux_a/src/f.rs|3\n\
         crates/sdk/vmux_b/src/g.rs|1\n\
         crates/sdk/vmux_c/src/h.rs|1\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    assert!(
        parse_baseline("crates/sdk/vmux_b/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(
        parse_baseline("crates/sdk/vmux_a/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|0\n").is_err());
    assert!(parse_baseline("crates/product/vmux_a/src/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_test/src/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/tests/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs\n").is_err());
}

fn collect_sdk_unwrap_calls(root: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    walk_sdk_production_sources(root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let count = count_unwrap_calls(&file);
        if count > 0 {
            counts.insert(rel_path.to_string_lossy().replace('\\', "/"), count);
        }
    });
    counts
}

fn count_unwrap_calls(file: &File) -> usize {
    let mut visitor = UnwrapVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Default)]
struct UnwrapVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for UnwrapVisitor {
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

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if call.method == "unwrap" && call.args.is_empty() {
            self.count += 1;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let is_stringify = mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "stringify");
        if !is_stringify {
            self.count += count_unwrap_calls_in_tokens(mac.tokens.clone());
        }
    }
}

fn count_unwrap_calls_in_tokens(tokens: TokenStream) -> usize {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut count = 0;
    for (index, tree) in trees.iter().enumerate() {
        if let TokenTree::Group(group) = tree {
            count += count_unwrap_calls_in_tokens(group.stream());
            continue;
        }
        let TokenTree::Punct(punct) = tree else {
            continue;
        };
        if punct.as_char() != '.' || punct.spacing() != Spacing::Alone {
            continue;
        }
        if index > 0 && is_punct_at(&trees, index - 1, '.') {
            continue;
        }
        let Some(TokenTree::Ident(ident)) = trees.get(index + 1) else {
            continue;
        };
        if ident != "unwrap" {
            continue;
        }
        if let Some(TokenTree::Group(group)) = trees.get(index + 2)
            && group.delimiter() == Delimiter::Parenthesis
            && group.stream().is_empty()
        {
            count += 1;
        }
    }
    count
}

fn is_punct_at(trees: &[TokenTree], index: usize, ch: char) -> bool {
    matches!(trees.get(index), Some(TokenTree::Punct(punct)) if punct.as_char() == ch)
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
                "{rel}: found {count} production `.unwrap()` call(s), baseline allows {allowed}"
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

fn evaluate_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        match base.get(rel).copied() {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(base_count) if count > base_count => violations.push(format!(
                "{rel}: baseline count increased from {base_count} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_no = index + 1;
        let Some((path, count_str)) = line.split_once('|') else {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<path>|<count>`)"
            ));
        };
        if path.is_empty()
            || !path.starts_with("crates/sdk/")
            || path.starts_with("crates/sdk/vmux_test/")
            || !path.contains("/src/")
            || !path.ends_with(".rs")
            || count_str.contains('|')
        {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<crates/sdk/<crate>/src/.../*.rs>|<count>`)"
            ));
        }
        let count: usize = count_str
            .parse()
            .map_err(|_| format!("line {line_no}: invalid count `{count_str}` in `{line}`"))?;
        if count == 0 {
            return Err(format!(
                "line {line_no}: baseline count must be > 0 for `{path}`"
            ));
        }
        if let Some(prev) = previous
            && path <= prev
        {
            return Err(format!(
                "line {line_no}: baseline must be strictly sorted and deduplicated (`{path}` after `{prev}`)"
            ));
        }
        previous = Some(path);
        entries.insert(path.to_string(), count);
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

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(node) => &node.attrs,
        TraitItem::Fn(node) => &node.attrs,
        TraitItem::Type(node) => &node.attrs,
        TraitItem::Macro(node) => &node.attrs,
        _ => &[],
    }
}

fn expr_attrs(expr: &Expr) -> &[Attribute] {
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

fn has_test_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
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

fn walk_sdk_production_sources(root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let sdk_dir = root.join("crates/sdk");
    let Ok(entries) = fs::read_dir(&sdk_dir) else {
        return;
    };
    let mut crate_dirs: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    crate_dirs.sort();
    for crate_dir in crate_dirs {
        if crate_dir.file_name().and_then(|name| name.to_str()) == Some("vmux_test") {
            continue;
        }
        let src_dir = crate_dir.join("src");
        if src_dir.is_dir() {
            walk_production_sources(&src_dir, root, visit_file);
        }
    }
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
