use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item, Meta, Stmt,
    Token, TraitItem, Variant,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/vmux_lint_allows.baseline";

#[test]
fn production_sources_do_not_add_or_retain_stale_vmux_lint_allows() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid vmux_lint_allows.baseline");
    let current = collect_workspace_vmux_lint_allows(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "production sources must not add new `vmux_*` lint suppressions (`#[allow(...)]` / `#[expect(...)]`) or retain stale entries in {BASELINE_REL_PATH} (VMX-1003):\n{}",
        violations.join("\n")
    );
}

#[test]
fn vmux_lint_allows_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid vmux_lint_allows.baseline");
    assert!(
        current.is_empty(),
        "{BASELINE_REL_PATH} is drained and locked at 0; do not re-add entries"
    );

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base vmux_lint_allows.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn vmux_lint_allows_detects_allow_expect_inner_cfg_attr_and_ignores_tests_and_other_lints() {
    let flagged_source = r#"
        #![allow(vmux_ecs_free_fn)]
        #![expect(vmux_system_name, reason = "legacy")]

        #[allow(unknown_lints, vmux_ecs_ownership)]
        struct Legacy {
            #[allow(unknown_lints, vmux_ecs_ownership)]
            field: usize,
        }

        #[expect(vmux_ecs_pure_data)]
        impl Legacy {
            #[cfg_attr(not(test), allow(vmux_ecs_ownership))]
            fn legacy_method(&self) -> usize {
                self.field
            }
        }

        #[cfg_attr(unix, cfg_attr(not(test), expect(unknown_lints, vmux_exported_system)))]
        pub fn exported_system() {}

        #[allow(dylint::vmux_ecs_runtime, vmux_ecs_free_fn)]
        fn helper() {}

        #[allow(clippy::too_many_arguments)]
        #[allow(dead_code)]
        #[expect(unused_variables)]
        #[deny(vmux_ecs_ownership)]
        #[warn(vmux_ecs_free_fn)]
        fn clean_attrs(_a: usize) {}

        #[cfg_attr(test, allow(vmux_ecs_ownership))]
        #[cfg_attr(all(test, unix), expect(vmux_ecs_pure_data))]
        struct TestOnlyCfgAttr;

        #[cfg(test)]
        #[allow(unknown_lints, vmux_ecs_ownership)]
        struct TestOnlyStruct;

        #[test]
        #[allow(unknown_lints, vmux_ecs_free_fn)]
        fn unit_test() {
            #[allow(vmux_ecs_pure_data)]
            let _x = 1;
        }

        #[cfg(test)]
        mod tests {
            #![allow(vmux_ecs_ownership)]

            #[expect(vmux_ecs_free_fn)]
            fn in_test_mod() {}
        }
    "#;
    let flagged = syn::parse_file(flagged_source).expect("parse flagged fixture");
    assert_eq!(
        count_vmux_lint_allows(&flagged),
        BTreeMap::from([
            ("vmux_ecs_free_fn".to_string(), 2),
            ("vmux_ecs_ownership".to_string(), 3),
            ("vmux_ecs_pure_data".to_string(), 1),
            ("vmux_ecs_runtime".to_string(), 1),
            ("vmux_exported_system".to_string(), 1),
            ("vmux_system_name".to_string(), 1),
        ])
    );

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]
        #![allow(unknown_lints, vmux_ecs_ownership)]

        #[expect(vmux_ecs_free_fn)]
        fn test_helper() {}
        "#,
    )
    .expect("parse test-only file");
    assert!(count_vmux_lint_allows(&test_only_file).is_empty());

    let clean_file = syn::parse_file(
        r#"
        #![allow(dead_code)]

        #[allow(clippy::type_complexity)]
        #[expect(unused)]
        pub struct Clean;
        "#,
    )
    .expect("parse clean file");
    assert!(count_vmux_lint_allows(&clean_file).is_empty());
}

#[test]
fn vmux_lint_allows_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink() {
    let baseline = parse_baseline(
        "crates/a/src/f.rs|vmux_ecs_free_fn|1\n\
         crates/a/src/f.rs|vmux_ecs_ownership|2\n\
         crates/b/src/g.rs|vmux_ecs_ownership|1\n",
    )
    .expect("valid baseline");

    assert!(evaluate_source_ratchet(&baseline, &baseline).is_empty());

    let grown = BTreeMap::from([
        (
            (
                "crates/a/src/f.rs".to_string(),
                "vmux_ecs_free_fn".to_string(),
            ),
            1,
        ),
        (
            (
                "crates/a/src/f.rs".to_string(),
                "vmux_ecs_ownership".to_string(),
            ),
            3,
        ),
        (
            (
                "crates/b/src/g.rs".to_string(),
                "vmux_ecs_ownership".to_string(),
            ),
            1,
        ),
        (
            (
                "crates/c/src/h.rs".to_string(),
                "vmux_ecs_pure_data".to_string(),
            ),
            1,
        ),
    ]);
    let grown_violations = evaluate_source_ratchet(&grown, &baseline);
    assert_eq!(grown_violations.len(), 2);
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/a/src/f.rs") && v.contains("vmux_ecs_ownership"))
    );
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/c/src/h.rs") && v.contains("vmux_ecs_pure_data"))
    );

    let shrunk_source = BTreeMap::from([
        (
            (
                "crates/a/src/f.rs".to_string(),
                "vmux_ecs_free_fn".to_string(),
            ),
            1,
        ),
        (
            (
                "crates/a/src/f.rs".to_string(),
                "vmux_ecs_ownership".to_string(),
            ),
            1,
        ),
    ]);
    let stale_violations = evaluate_source_ratchet(&shrunk_source, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/a/src/f.rs") && v.contains("stale"))
    );
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/b/src/g.rs") && v.contains("stale"))
    );

    let shrunk_baseline = parse_baseline(
        "crates/a/src/f.rs|vmux_ecs_free_fn|1\n\
         crates/a/src/f.rs|vmux_ecs_ownership|1\n",
    )
    .expect("valid shrunk baseline");
    assert!(evaluate_source_ratchet(&shrunk_source, &shrunk_baseline).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/a/src/f.rs|vmux_ecs_free_fn|1\n\
         crates/a/src/f.rs|vmux_ecs_ownership|3\n\
         crates/b/src/g.rs|vmux_ecs_ownership|1\n\
         crates/c/src/h.rs|vmux_ecs_pure_data|1\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    let promoted_base = parse_baseline(
        "crates/b/src/g.rs|vmux_ecs_ownership|1\n\
         crates/product/vmux_demo/src/f.rs|vmux_ecs_ownership|2\n",
    )
    .expect("valid promoted base");
    let promoted = parse_baseline(
        "crates/b/src/g.rs|vmux_ecs_ownership|1\n\
         crates/sdk/vmux_demo/src/f.rs|vmux_ecs_ownership|2\n",
    )
    .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &promoted_base).is_empty());

    let promoted_grown = parse_baseline(
        "crates/b/src/g.rs|vmux_ecs_ownership|1\n\
         crates/sdk/vmux_demo/src/f.rs|vmux_ecs_ownership|3\n",
    )
    .expect("valid promoted grown");
    assert_eq!(
        evaluate_baseline_growth(&promoted_grown, &promoted_base).len(),
        1
    );

    let promoted_duplicated = parse_baseline(
        "crates/b/src/g.rs|vmux_ecs_ownership|1\n\
         crates/product/vmux_demo/src/f.rs|vmux_ecs_ownership|2\n\
         crates/sdk/vmux_demo/src/f.rs|vmux_ecs_ownership|2\n",
    )
    .expect("valid promoted duplicated");
    assert_eq!(
        evaluate_baseline_growth(&promoted_duplicated, &promoted_base).len(),
        1
    );

    assert!(
        parse_baseline(
            "crates/b/src/a.rs|vmux_ecs_ownership|1\ncrates/a/src/a.rs|vmux_ecs_ownership|1\n"
        )
        .is_err()
    );
    assert!(
        parse_baseline(
            "crates/a/src/a.rs|vmux_ecs_ownership|1\ncrates/a/src/a.rs|vmux_ecs_ownership|1\n"
        )
        .is_err()
    );
    assert!(parse_baseline("crates/a/src/a.rs|vmux_ecs_ownership|0\n").is_err());
    assert!(parse_baseline("crates/a/src/a.rs|dead_code|1\n").is_err());
    assert!(parse_baseline("crates/a/src/a.rs|vmux_ecs_ownership\n").is_err());
}

fn collect_workspace_vmux_lint_allows(root: &Path) -> BTreeMap<(String, String), usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for (lint, count) in count_vmux_lint_allows(&file) {
            if count > 0 {
                counts.insert((rel.clone(), lint), count);
            }
        }
    });
    counts
}

fn count_vmux_lint_allows(file: &File) -> BTreeMap<String, usize> {
    let mut visitor = LintAllowVisitor::default();
    visitor.visit_file(file);
    visitor.counts
}

#[derive(Default)]
struct LintAllowVisitor {
    counts: BTreeMap<String, usize>,
}

impl<'ast> Visit<'ast> for LintAllowVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if is_test_only_cfg(&file.attrs) {
            return;
        }
        visit::visit_file(self, file);
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let attrs = impl_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let attrs = trait_item_attrs(item);
        if is_test_only_cfg(attrs) || has_test_attr(attrs) {
            return;
        }
        visit::visit_trait_item(self, item);
    }

    fn visit_foreign_item(&mut self, item: &'ast ForeignItem) {
        if is_test_only_cfg(foreign_item_attrs(item)) {
            return;
        }
        visit::visit_foreign_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let attrs = match stmt {
            Stmt::Local(local) => local.attrs.as_slice(),
            Stmt::Macro(stmt_macro) => stmt_macro.attrs.as_slice(),
            Stmt::Expr(expr, _) => expr_attrs(expr),
            Stmt::Item(_) => &[],
        };
        if is_test_only_cfg(attrs) {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if is_test_only_cfg(expr_attrs(expr)) {
            return;
        }
        visit::visit_expr(self, expr);
    }

    fn visit_field(&mut self, field: &'ast Field) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field(self, field);
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field_value(self, field);
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if is_test_only_cfg(&variant.attrs) {
            return;
        }
        visit::visit_variant(self, variant);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if is_test_only_cfg(&arm.attrs) {
            return;
        }
        visit::visit_arm(self, arm);
    }

    fn visit_fn_arg(&mut self, arg: &'ast FnArg) {
        let attrs = match arg {
            FnArg::Receiver(receiver) => receiver.attrs.as_slice(),
            FnArg::Typed(typed) => typed.attrs.as_slice(),
        };
        if is_test_only_cfg(attrs) {
            return;
        }
        visit::visit_fn_arg(self, arg);
    }

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        collect_vmux_lints_from_meta(&attr.meta, &mut self.counts);
    }
}

fn collect_vmux_lints_from_meta(meta: &Meta, counts: &mut BTreeMap<String, usize>) {
    let Meta::List(list) = meta else {
        return;
    };
    let Some(last) = list.path.segments.last() else {
        return;
    };
    let name = last.ident.to_string();
    if name == "cfg_attr" {
        let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
        let Ok(items) = parser.parse2(list.tokens.clone()) else {
            return;
        };
        let Some(condition) = items.first() else {
            return;
        };
        if cfg_requires_test(condition) {
            return;
        }
        for nested in items.iter().skip(1) {
            collect_vmux_lints_from_meta(nested, counts);
        }
        return;
    }
    if !matches!(name.as_str(), "allow" | "expect") {
        return;
    }
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return;
    };
    for item in items {
        let Meta::Path(path) = item else {
            continue;
        };
        if let Some(segment) = path.segments.last() {
            let lint = segment.ident.to_string();
            if lint.starts_with("vmux_") {
                *counts.entry(lint).or_insert(0) += 1;
            }
        }
    }
}

fn evaluate_source_ratchet(
    current: &BTreeMap<(String, String), usize>,
    baseline: &BTreeMap<(String, String), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = baseline.get(key).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{} (`{}`): found {count} `vmux_*` lint suppression(s), baseline allows {allowed}",
                key.0, key.1
            ));
        }
    }
    for (key, &allowed) in baseline {
        let actual = current.get(key).copied().unwrap_or(0);
        if actual < allowed {
            if actual == 0 {
                violations.push(format!(
                    "{} (`{}`): stale baseline entry (baseline allows {allowed}, source has 0); remove from {BASELINE_REL_PATH}",
                    key.0, key.1
                ));
            } else {
                violations.push(format!(
                    "{} (`{}`): stale baseline count (baseline allows {allowed}, source has {actual}); ratchet down to {actual} in {BASELINE_REL_PATH}",
                    key.0, key.1
                ));
            }
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<(String, String), usize>,
    base: &BTreeMap<(String, String), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        match lookup_base_entry(key, current, base) {
            None => violations.push(format!(
                "{} (`{}`): new baseline entry (count {count})",
                key.0, key.1
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{} (`{}`): baseline count increased from {base_count} to {count}",
                key.0, key.1
            )),
            Some(_) => {}
        }
    }
    violations
}

fn lookup_base_entry(
    key: &(String, String),
    current: &BTreeMap<(String, String), usize>,
    base: &BTreeMap<(String, String), usize>,
) -> Option<usize> {
    if let Some(&count) = base.get(key) {
        return Some(count);
    }
    let rest = key.0.strip_prefix("crates/sdk/")?;
    for old_prefix in ["crates/product/", "crates/product/feature/"] {
        let old_key = (format!("{old_prefix}{rest}"), key.1.clone());
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    None
}

fn parse_baseline(content: &str) -> Result<BTreeMap<(String, String), usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() || !parts[1].starts_with("vmux_") {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<vmux_* lint>|<count>`)",
                index + 1
            ));
        }
        let count: usize = parts[2].parse().map_err(|_| {
            format!(
                "line {}: invalid count `{}` in `{line}`",
                index + 1,
                parts[2]
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{}|{}`",
                index + 1,
                parts[0],
                parts[1]
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        let key = (parts[0].to_string(), parts[1].to_string());
        if entries.insert(key, count).is_some() {
            return Err(format!(
                "line {}: duplicate baseline key `{}|{}`",
                index + 1,
                parts[0],
                parts[1]
            ));
        }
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

fn foreign_item_attrs(item: &ForeignItem) -> &[Attribute] {
    match item {
        ForeignItem::Fn(node) => &node.attrs,
        ForeignItem::Static(node) => &node.attrs,
        ForeignItem::Type(node) => &node.attrs,
        ForeignItem::Macro(node) => &node.attrs,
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
