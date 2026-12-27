use std::collections::BTreeMap;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item, Meta, Stmt,
    Token, TraitItem, Variant,
};

use super::support::ast::{
    cfg_requires_test, expr_attrs, fn_arg_attrs, foreign_item_attrs, has_test_attr,
    impl_item_attrs, is_test_only_cfg, item_attrs, stmt_attrs, trait_item_attrs,
};
use super::support::workspace_index;

#[test]
fn production_sources_do_not_add_or_retain_stale_vmux_lint_allows() {
    let violations: Vec<String> = collect_workspace_vmux_lint_allows()
        .into_iter()
        .map(|((rel, lint), count)| {
            format!("{rel} (`{lint}`): found {count} `vmux_*` lint suppression(s)")
        })
        .collect();

    assert!(
        violations.is_empty(),
        "production sources must not suppress `vmux_*` lints via `#[allow(...)]` / `#[expect(...)]` (VMX-1003):\n{}",
        violations.join("\n")
    );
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

fn collect_workspace_vmux_lint_allows() -> BTreeMap<(String, String), usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            for (lint, count) in count_vmux_lint_allows(file) {
                if count > 0 {
                    counts.insert((meta.rel_path.clone(), lint), count);
                }
            }
        }
        counts
    })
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

    fn visit_foreign_item(&mut self, item: &'ast ForeignItem) {
        if !is_test_only_cfg(foreign_item_attrs(item)) {
            visit::visit_foreign_item(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if !is_test_only_cfg(stmt_attrs(stmt)) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if !is_test_only_cfg(expr_attrs(expr)) {
            visit::visit_expr(self, expr);
        }
    }

    fn visit_field(&mut self, field: &'ast Field) {
        if !is_test_only_cfg(&field.attrs) {
            visit::visit_field(self, field);
        }
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        if !is_test_only_cfg(&field.attrs) {
            visit::visit_field_value(self, field);
        }
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if !is_test_only_cfg(&variant.attrs) {
            visit::visit_variant(self, variant);
        }
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if !is_test_only_cfg(&arm.attrs) {
            visit::visit_arm(self, arm);
        }
    }

    fn visit_fn_arg(&mut self, arg: &'ast FnArg) {
        if !is_test_only_cfg(fn_arg_attrs(arg)) {
            visit::visit_fn_arg(self, arg);
        }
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
