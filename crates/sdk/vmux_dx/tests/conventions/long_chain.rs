use std::collections::BTreeMap;

use syn::visit::{self, Visit};
use syn::{
    Arm, Expr, ExprMethodCall, FieldValue, File, ForeignItem, ImplItem, Item, Stmt, TraitItem,
};

use super::support::ast::{
    expr_attrs, foreign_item_attrs, impl_item_attrs, is_test_only_cfg, is_test_only_cfg_or_test,
    item_attrs, stmt_attrs, trait_item_attrs,
};
use super::support::ratchet::{
    assert_count_baseline_not_grown_vs_merge_base, evaluate_count_baseline_growth,
    evaluate_count_ratchet, parse_sorted_counts, read_baseline_file,
};
use super::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/long_chain.baseline";
const LONG_CHAIN_THRESHOLD: usize = 5;

#[test]
fn production_sources_do_not_add_or_retain_stale_long_chains() {
    let baseline = parse_sorted_counts(
        &read_baseline_file(BASELINE_REL_PATH),
        false,
        validate_crates_rs_path,
    )
    .expect("valid long_chain.baseline");
    let current = collect_workspace_long_chains();
    let violations = evaluate_count_ratchet(
        &current,
        &baseline,
        "`.chain()` call(s) with >= 5 systems",
        BASELINE_REL_PATH,
    );

    assert!(
        violations.is_empty(),
        "production sources must not add new `.chain()` calls on tuples of >= {LONG_CHAIN_THRESHOLD} systems or retain stale entries in {BASELINE_REL_PATH}; split long system chains into a chained phase `SystemSet` enum (`configure_sets(..., (Phase::A, Phase::B, ...).chain())`) and register small focused system groups per phase:\n{}",
        violations.join("\n")
    );
}

#[test]
fn long_chain_baseline_is_sorted_valid_and_does_not_grow() {
    assert_count_baseline_not_grown_vs_merge_base(
        BASELINE_REL_PATH,
        false,
        true,
        validate_crates_rs_path,
    );
}

#[test]
fn long_chain_detector_flags_five_plus_tuples_and_allows_four_tuples_configure_sets_and_tests() {
    let source = r#"
        fn register(app: &mut App) {
            app.configure_sets(
                Update,
                (Set::A, Set::B, Set::C, Set::D, Set::E, Set::F).chain(),
            )
            .add_systems(Update, (s1, s2, s3, s4).chain())
            .add_systems(Update, (s1, s2, s3, s4, #[cfg(test)] s5).chain())
            .add_systems(Update, (a1, a2, a3, a4, a5).chain())
            .add_systems(Update, (b1, b2, b3, b4, b5, b6).chain_ignore_deferred())
            .add_systems(Update, ((c1, c2, c3).chain(), (c4, c5).chain()).chain())
            .add_systems(Update, (d1, d2, d3, d4, d5).in_set(Set::A));

            let _iter = [1, 2, 3, 4, 5].into_iter().chain([6]);
        }

        #[cfg(test)]
        fn test_only_chain(app: &mut App) {
            app.add_systems(Update, (t1, t2, t3, t4, t5).chain());
        }

        #[test]
        fn unit_test_chain() {
            let _ = (t1, t2, t3, t4, t5).chain();
        }

        #[cfg(test)]
        mod tests {
            fn in_test_mod(app: &mut App) {
                app.add_systems(Update, (t1, t2, t3, t4, t5).chain());
            }
        }
    "#;
    let file = syn::parse_file(source).expect("parse long_chain fixture");
    assert_eq!(count_file_long_chains(&file), 3);

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        fn test_file_chain(app: &mut App) {
            app.add_systems(Update, (t1, t2, t3, t4, t5).chain());
        }
        "#,
    )
    .expect("parse test-only file");
    assert_eq!(count_file_long_chains(&test_only_file), 0);
}

#[test]
fn long_chain_ratchet_rejects_growth_and_stale_entries() {
    let baseline = parse_sorted_counts(
        "crates/product/vmux_demo/src/a.rs|2\ncrates/sdk/vmux_demo/src/b.rs|1\n",
        false,
        validate_crates_rs_path,
    )
    .expect("valid baseline");

    let matching = baseline.clone();
    assert!(evaluate_count_ratchet(&matching, &baseline, "site(s)", BASELINE_REL_PATH).is_empty());

    let grown = BTreeMap::from([
        ("crates/product/vmux_demo/src/a.rs".to_string(), 3),
        ("crates/sdk/vmux_demo/src/b.rs".to_string(), 1),
        ("crates/sdk/vmux_demo/src/c.rs".to_string(), 1),
    ]);
    assert_eq!(
        evaluate_count_ratchet(&grown, &baseline, "site(s)", BASELINE_REL_PATH).len(),
        2
    );
    assert_eq!(
        evaluate_count_baseline_growth(&grown, &baseline, true).len(),
        2
    );

    let shrunk = BTreeMap::from([("crates/product/vmux_demo/src/a.rs".to_string(), 1)]);
    let stale = evaluate_count_ratchet(&shrunk, &baseline, "site(s)", BASELINE_REL_PATH);
    assert_eq!(stale.len(), 2);
    assert!(stale.iter().all(|msg| msg.contains("stale")));
    assert!(evaluate_count_baseline_growth(&shrunk, &baseline, true).is_empty());
}

fn validate_crates_rs_path(path: &str) -> Result<(), String> {
    if !path.starts_with("crates/") || !path.ends_with(".rs") {
        return Err(format!(
            "invalid baseline path `{path}` (expected `crates/.../*.rs`)"
        ));
    }
    Ok(())
}

fn collect_workspace_long_chains() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            let count = count_file_long_chains(file);
            if count > 0 {
                counts.insert(meta.rel_path.clone(), count);
            }
        }
        counts
    })
}

fn count_file_long_chains(file: &File) -> usize {
    let mut visitor = LongChainVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Default)]
struct LongChainVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for LongChainVisitor {
    fn visit_file(&mut self, file: &'ast File) {
        if !is_test_only_cfg_or_test(&file.attrs) {
            visit::visit_file(self, file);
        }
    }

    fn visit_item(&mut self, item: &'ast Item) {
        if !is_test_only_cfg_or_test(item_attrs(item)) {
            visit::visit_item(self, item);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if !is_test_only_cfg_or_test(impl_item_attrs(item)) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        if !is_test_only_cfg_or_test(trait_item_attrs(item)) {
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
        let method = call.method.to_string();
        if method == "configure_sets" {
            self.visit_expr(&call.receiver);
            return;
        }
        if matches!(method.as_str(), "chain" | "chain_ignore_deferred")
            && call.args.is_empty()
            && is_tuple_expr(&call.receiver)
        {
            if count_chain_systems(&call.receiver) >= LONG_CHAIN_THRESHOLD {
                self.count += 1;
            }
            return;
        }
        visit::visit_expr_method_call(self, call);
    }
}

fn unwrap_expr(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Group(group) => expr = &group.expr,
            Expr::Paren(paren) => expr = &paren.expr,
            _ => return expr,
        }
    }
}

fn is_tuple_expr(expr: &Expr) -> bool {
    matches!(unwrap_expr(expr), Expr::Tuple(_))
}

fn count_chain_systems(expr: &Expr) -> usize {
    if is_test_only_cfg(expr_attrs(expr)) {
        return 0;
    }
    match unwrap_expr(expr) {
        Expr::Tuple(tuple) => tuple.elems.iter().map(count_chain_systems).sum(),
        Expr::MethodCall(call)
            if matches!(
                call.method.to_string().as_str(),
                "chain"
                    | "chain_ignore_deferred"
                    | "in_set"
                    | "before"
                    | "after"
                    | "before_ignore_deferred"
                    | "after_ignore_deferred"
                    | "run_if"
                    | "distributive_run_if"
                    | "ambiguous_with"
                    | "ambiguous_with_all"
            ) =>
        {
            count_chain_systems(&call.receiver)
        }
        _ => 1,
    }
}
