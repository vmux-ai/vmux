use std::collections::BTreeMap;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{Arm, Expr, ExprMethodCall, FieldValue, File, ImplItem, Item, Macro, Stmt, TraitItem};

use super::support::ast::{
    expr_attrs, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs, stmt_attrs,
    trait_item_attrs,
};
use super::support::workspace_index;

const UNWRAP_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/product_unwrap_used.baseline";
const EXPECT_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/product_expect_used.baseline";

#[test]
fn product_unwrap_used() {
    let baseline_path = workspace_index().root().join(UNWRAP_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; product production sources are permanently locked at 0 `.unwrap()` calls (VMX-1047)",
        baseline_path.display()
    );
    let (current, _) = collect_product_panic_calls();
    let violations: Vec<String> = current
        .iter()
        .map(|(rel, count)| format!("{rel}: found {count} production `.unwrap()` call(s)"))
        .collect();

    assert!(
        current.is_empty(),
        "product production sources in crates/product/**/src/**/*.rs are permanently locked at 0 `.unwrap()` calls (VMX-1047); propagate errors or handle None explicitly:\n{}",
        violations.join("\n")
    );
}

#[test]
fn product_unwrap_used_baseline_is_permanently_retired() {
    let baseline_path = workspace_index().root().join(UNWRAP_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "product_unwrap_used debt is permanently retired; do not restore {UNWRAP_BASELINE_REL_PATH}"
    );
}

#[test]
fn product_expect_used() {
    let baseline_path = workspace_index().root().join(EXPECT_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; product production sources are permanently locked at 0 `.expect(...)` calls (VMX-1047)",
        baseline_path.display()
    );
    let (_, current) = collect_product_panic_calls();
    let violations: Vec<String> = current
        .iter()
        .map(|(rel, count)| format!("{rel}: found {count} production `.expect(...)` call(s)"))
        .collect();

    assert!(
        current.is_empty(),
        "product production sources in crates/product/**/src/**/*.rs are permanently locked at 0 `.expect(...)` calls (VMX-1047); propagate errors or handle None explicitly:\n{}",
        violations.join("\n")
    );
}

#[test]
fn product_expect_used_baseline_is_permanently_retired() {
    let baseline_path = workspace_index().root().join(EXPECT_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "product_expect_used debt is permanently retired; do not restore {EXPECT_BASELINE_REL_PATH}"
    );
}

#[test]
fn product_panic_safety_detects_production_unwrap_and_expect_and_ignores_tests() {
    let source = r#"
        #[expect(dead_code)]
        fn production(opt: Option<Option<usize>>, res: Result<usize, ()>) -> usize {
            let a = opt.unwrap().unwrap();
            let b = res.expect("must exist");
            let c = format!("{} {}", Some(1).unwrap(), Some(2).expect("in macro"));
            let d = format!("{}", Some(3).expect(&format!("{a}, {b}")));
            let _ = Some(4).expect("trailing comma",);
            let _ = stringify!(foo.unwrap(), bar.expect("ignored"));
            let _ = "literal.unwrap() literal.expect(\"ignored\")";
            let _ = opt.unwrap_or_default();
            let _ = res.unwrap_or(0);
            let _ = res.unwrap_or_else(|_| 0);
            #[cfg(test)]
            let _ = Some(9).unwrap();
            #[cfg(test)]
            let _ = Some(9).expect("test stmt");
            let _ = (c, d);
            a + b
        }

        struct Custom;
        impl Custom {
            fn unwrap(&self, _arg: usize) -> usize {
                0
            }
            fn expect(&self, _a: &str, _b: usize) -> usize {
                0
            }
        }

        fn custom_methods(c: &Custom) -> usize {
            c.unwrap(1) + c.expect("two", 2)
        }

        #[cfg(test)]
        fn cfg_test_fn() {
            let _ = Some(1).unwrap();
            let _ = Some(1).expect("cfg test fn");
        }

        #[test]
        fn unit_test_fn() {
            let _ = Some(1).unwrap();
            let _ = Some(1).expect("unit test fn");
        }

        #[cfg(test)]
        mod tests {
            fn helper() {
                let _ = Some(1).unwrap();
                let _ = Some(1).expect("test mod");
            }
        }
    "#;
    let parsed = syn::parse_file(source).expect("parse fixture");
    assert_eq!(
        count_panic_calls(&parsed),
        PanicCounts {
            unwrap: 3,
            expect: 4
        }
    );

    let test_only = syn::parse_file(
        "#![cfg(test)]\nfn only_test() { let _ = Some(1).unwrap(); let _ = Some(2).expect(\"t\"); }",
    )
    .expect("parse test-only file");
    assert_eq!(
        count_panic_calls(&test_only),
        PanicCounts {
            unwrap: 0,
            expect: 0,
        }
    );

    let clean = syn::parse_file(
        r#"
        fn safe(opt: Option<usize>, res: Result<usize, &'static str>) -> Result<usize, &'static str> {
            let value = opt.ok_or("missing")?;
            Ok(value + res?)
        }
        "#,
    )
    .expect("parse clean file");
    assert_eq!(
        count_panic_calls(&clean),
        PanicCounts {
            unwrap: 0,
            expect: 0,
        }
    );
}

fn collect_product_panic_calls() -> (BTreeMap<String, usize>, BTreeMap<String, usize>) {
    workspace_index().with_parsed_files(|workspace| {
        let mut unwrap_counts = BTreeMap::new();
        let mut expect_counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            if !meta.is_product || !meta.rel_path.contains("/src/") {
                continue;
            }
            let counts = count_panic_calls(file);
            if counts.unwrap > 0 {
                unwrap_counts.insert(meta.rel_path.clone(), counts.unwrap);
            }
            if counts.expect > 0 {
                expect_counts.insert(meta.rel_path.clone(), counts.expect);
            }
        }
        (unwrap_counts, expect_counts)
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PanicCounts {
    unwrap: usize,
    expect: usize,
}

fn count_panic_calls(file: &File) -> PanicCounts {
    let mut visitor = PanicCallVisitor::default();
    visitor.visit_file(file);
    visitor.counts
}

#[derive(Default)]
struct PanicCallVisitor {
    counts: PanicCounts,
}

impl<'ast> Visit<'ast> for PanicCallVisitor {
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
        if !is_test_only_cfg(stmt_attrs(stmt)) {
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
            self.counts.unwrap += 1;
        } else if call.method == "expect" && call.args.len() == 1 {
            self.counts.expect += 1;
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
            let nested = count_panic_calls_in_tokens(mac.tokens.clone());
            self.counts.unwrap += nested.unwrap;
            self.counts.expect += nested.expect;
        }
    }
}

fn count_panic_calls_in_tokens(tokens: TokenStream) -> PanicCounts {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut counts = PanicCounts::default();
    for (index, tree) in trees.iter().enumerate() {
        if let TokenTree::Group(group) = tree {
            let nested = count_panic_calls_in_tokens(group.stream());
            counts.unwrap += nested.unwrap;
            counts.expect += nested.expect;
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
        let Some(TokenTree::Group(group)) = trees.get(index + 2) else {
            continue;
        };
        if group.delimiter() != Delimiter::Parenthesis {
            continue;
        }
        if ident == "unwrap" && group.stream().is_empty() {
            counts.unwrap += 1;
        } else if ident == "expect" && is_single_arg_tokens(group.stream()) {
            counts.expect += 1;
        }
    }
    counts
}

fn is_single_arg_tokens(stream: TokenStream) -> bool {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    if trees.is_empty() {
        return false;
    }
    let last_index = trees.len() - 1;
    let mut saw_non_comma = false;
    for (index, tree) in trees.iter().enumerate() {
        if let TokenTree::Punct(punct) = tree
            && punct.as_char() == ','
        {
            if index == last_index && saw_non_comma {
                return true;
            }
            return false;
        }
        saw_non_comma = true;
    }
    saw_non_comma
}

fn is_punct_at(trees: &[TokenTree], index: usize, ch: char) -> bool {
    matches!(trees.get(index), Some(TokenTree::Punct(punct)) if punct.as_char() == ch)
}
