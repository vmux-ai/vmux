use std::collections::BTreeMap;

use syn::visit::{self, Visit};
use syn::{
    Expr, File, ForeignItem, ImplItem, Item, ItemType, PathArguments, Stmt, TraitItem, Type,
};

use super::support::ast::{
    expr_attrs, foreign_item_attrs, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs,
    stmt_attrs, trait_item_attrs,
};
use super::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/query_type_alias.baseline";

#[test]
fn production_sources_have_zero_query_type_aliases() {
    let baseline_path = workspace_index().root().join(BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 `type ... = Query<...>` aliases (VMX-1025)",
        baseline_path.display()
    );
    let current = collect_workspace_query_type_aliases();
    let violations: Vec<String> = current
        .iter()
        .map(|(rel, count)| {
            format!("{rel}: found {count} production `type ... = Query<...>` alias(es)")
        })
        .collect();

    assert!(
        current.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 `type ... = Query<...>` aliases (VMX-1025); use inline `Query<...>` or `#[derive(QueryData)]` / `#[derive(QueryFilter)]` instead:\n{}",
        violations.join("\n")
    );
}

#[test]
fn query_type_alias_detector_catches_query_aliases_and_ignores_tests_and_other_aliases() {
    let source = r#"
        type SimpleQuery<'w, 's> = Query<'w, 's, &'static A>;
        pub(crate) type PreludeQuery<'w, 's, T> =
            bevy_ecs::prelude::Query<'w, 's, (&'static A, &'static mut B), With<T>>;
        pub(super) type SystemQuery<'w, 's> = bevy_ecs::system::Query<'w, 's, Entity>;
        type BevyPreludeQuery<'w, 's> = bevy::prelude::Query<'w, 's, &'static A>;

        mod nested {
            type InnerQuery<'w, 's> = Query<'w, 's, &'static A>;
        }

        fn helper() {
            type LocalQuery<'w, 's> = Query<'w, 's, &'static A>;
        }

        type Result<T> = std::result::Result<T, String>;
        type Items = Vec<u32>;
        type PlainQuery = OtherQuery;
        type FilterTuple = (With<A>, Without<B>);

        #[cfg(test)]
        type TestItemQuery<'w, 's> = Query<'w, 's, &'static A>;

        #[test]
        fn unit_test() {
            type InTestFn<'w, 's> = Query<'w, 's, &'static A>;
        }

        #[cfg(test)]
        mod tests {
            type InTestMod<'w, 's> = Query<'w, 's, &'static A>;
        }
    "#;
    let parsed = syn::parse_file(source).expect("parse fixture");
    assert_eq!(count_file_query_type_aliases(&parsed), 6);

    let test_only =
        syn::parse_file("#![cfg(test)]\ntype TestFileQuery<'w, 's> = Query<'w, 's, &'static A>;\n")
            .expect("parse test-only file");
    assert_eq!(count_file_query_type_aliases(&test_only), 0);
}

fn collect_workspace_query_type_aliases() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut totals = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            let count = count_file_query_type_aliases(file);
            if count > 0 {
                totals.insert(meta.rel_path.clone(), count);
            }
        }
        totals
    })
}

fn count_file_query_type_aliases(file: &File) -> usize {
    let mut visitor = QueryTypeAliasVisitor::default();
    visitor.visit_file(file);
    visitor.count
}

#[derive(Default)]
struct QueryTypeAliasVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for QueryTypeAliasVisitor {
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

    fn visit_item_type(&mut self, item: &'ast ItemType) {
        if is_query_type(&item.ty) {
            self.count += 1;
        }
        visit::visit_item_type(self, item);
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
}

fn is_query_type(ty: &Type) -> bool {
    match ty {
        Type::Group(group) => is_query_type(&group.elem),
        Type::Paren(paren) => is_query_type(&paren.elem),
        Type::Path(type_path) => {
            if type_path.qself.is_some() {
                return false;
            }
            let Some(last) = type_path.path.segments.last() else {
                return false;
            };
            last.ident == "Query" && matches!(last.arguments, PathArguments::AngleBracketed(_))
        }
        _ => false,
    }
}
