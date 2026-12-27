use std::collections::BTreeMap;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{Arm, Expr, ExprMethodCall, FieldValue, File, ImplItem, Item, Macro, Stmt, TraitItem};

use super::support::ast::{
    expr_attrs, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs, trait_item_attrs,
};
use super::support::workspace_index;

#[test]
fn sdk_production_sources_have_zero_unwrap_calls() {
    let baseline_path = workspace_index()
        .root()
        .join("crates/sdk/vmux_dx/tests/conventions/sdk_unwrap_used.baseline");
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; SDK production sources are permanently locked at 0 `.unwrap()` calls (VMX-1013)",
        baseline_path.display()
    );
    let current = collect_sdk_unwrap_calls();
    let violations: Vec<String> = current
        .iter()
        .map(|(rel, count)| format!("{rel}: found {count} production `.unwrap()` call(s)"))
        .collect();

    assert!(
        current.is_empty(),
        "SDK production sources in crates/sdk/*/src/ (excluding crates/sdk/vmux_test/) are permanently locked at 0 `.unwrap()` calls (VMX-1013); propagate errors or handle None explicitly:\n{}",
        violations.join("\n")
    );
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

fn collect_sdk_unwrap_calls() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.sdk_production_files() {
            if !meta.rel_path.contains("/src/")
                || meta.rel_path.starts_with("crates/sdk/vmux_test/")
            {
                continue;
            }
            let count = count_unwrap_calls(file);
            if count > 0 {
                counts.insert(meta.rel_path.clone(), count);
            }
        }
        counts
    })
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
