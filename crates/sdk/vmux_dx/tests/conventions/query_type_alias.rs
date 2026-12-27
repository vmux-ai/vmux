use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};
use syn::{
    Expr, File, ForeignItem, GenericArgument, ImplItem, Item, ItemType, PathArguments, Stmt,
    TraitItem, Type,
};

use super::support::ast::{
    expr_attrs, foreign_item_attrs, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs,
    stmt_attrs, trait_item_attrs,
};
use super::support::ratchet::{
    assert_set_baseline_not_grown_vs_merge_base, evaluate_set_baseline_growth,
    parse_sorted_entries, read_baseline_file,
};
use super::support::workspace_index;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/query_type_alias.baseline";
const TUPLE_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/query_tuple_alias.baseline";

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
fn query_tuple_aliases_do_not_exceed_baseline() {
    let baseline = parse_sorted_entries(
        &read_baseline_file(TUPLE_BASELINE_REL_PATH),
        false,
        validate_pipe_alias_entry,
    )
    .expect("valid query_tuple_alias.baseline");
    let current = collect_workspace_query_tuple_aliases();
    let errors = evaluate_query_tuple_lock(&current, &baseline);
    assert!(errors.is_empty(), "{}", errors.join("\n\n"));
}

#[test]
fn query_tuple_alias_baseline_is_sorted_valid_and_does_not_grow() {
    assert_set_baseline_not_grown_vs_merge_base(
        TUPLE_BASELINE_REL_PATH,
        false,
        true,
        validate_pipe_alias_entry,
    );
}

#[test]
fn query_tuple_alias_detector_catches_ecs_tuples_and_filters_and_allows_query_data() {
    let source = r#"
        type PromptDirectoryRow<'a> = (
            &'a ChildOf,
            &'a TreeDirectory,
            Option<&'a ExplorerDirectoryEntries>,
        );
        type RunRow = (Entity, &'static DemoRunBound, &'static mut DemoRunPhase);
        type SnapshotResultFilter = Or<(With<A>, With<B>)>;
        type ActiveRequest = (Without<Failed>, Without<Complete>);
        type RefTuple<'a> = (Entity, Option<Ref<'a, StackProjection>>);
        type HasTuple<'a> = (Entity, Has<Active>, &'a Window);

        #[derive(QueryData)]
        struct PromptDirectory {
            parent: &'static ChildOf,
            dir: &'static TreeDirectory,
            entries: Option<&'static ExplorerDirectoryEntries>,
        }

        #[derive(QueryFilter)]
        struct ActiveFilter {
            _a: Without<Failed>,
            _b: Without<Complete>,
        }

        type BindingKey = (TypeId, &'static str);
        type StampRow = (PathBuf, String);
        type LiveBanner = (&'static str, Option<String>, Duration);
        type Result<T> = std::result::Result<T, String>;
        type BytesRef<'a> = (&'a [u8], &'a str);

        #[cfg(test)]
        type TestRow<'a> = (&'a A, &'a B);

        #[cfg(test)]
        mod tests {
            type InTestModFilter = Or<(With<A>, With<B>)>;
        }
    "#;
    let parsed = syn::parse_file(source).expect("parse fixture");
    let found = collect_file_query_tuple_aliases(&parsed);
    let expected: BTreeSet<String> = [
        "ActiveRequest",
        "HasTuple",
        "PromptDirectoryRow",
        "RefTuple",
        "RunRow",
        "SnapshotResultFilter",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(found, expected);

    let baseline: BTreeSet<String> = ["crates/sdk/a/src/lib.rs|ExistingRow".to_string()].into();
    let with_new: BTreeSet<String> = [
        "crates/sdk/a/src/lib.rs|ExistingRow".to_string(),
        "crates/sdk/a/src/lib.rs|PromptDirectoryRow".to_string(),
    ]
    .into();
    let lock_errors = evaluate_query_tuple_lock(&with_new, &baseline);
    assert_eq!(lock_errors.len(), 1);
    assert!(lock_errors[0].contains("PromptDirectoryRow"));
    assert!(lock_errors[0].contains("#[derive(QueryData)]"));

    let shrunk = BTreeSet::new();
    let stale_errors = evaluate_query_tuple_lock(&shrunk, &baseline);
    assert_eq!(stale_errors.len(), 1);
    assert!(stale_errors[0].contains("stale entries"));

    assert!(evaluate_set_baseline_growth(&shrunk, &baseline, true).is_empty());
    assert_eq!(
        evaluate_set_baseline_growth(&with_new, &baseline, true).len(),
        1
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

fn collect_workspace_query_tuple_aliases() -> BTreeSet<String> {
    workspace_index().with_parsed_files(|workspace| {
        let mut entries = BTreeSet::new();
        for (meta, file) in workspace.production_files() {
            if !meta.rel_path.contains("/src/") {
                continue;
            }
            for name in collect_file_query_tuple_aliases(file) {
                entries.insert(format!("{}|{name}", meta.rel_path));
            }
        }
        entries
    })
}

fn collect_file_query_tuple_aliases(file: &File) -> BTreeSet<String> {
    let mut visitor = QueryTupleAliasVisitor::default();
    visitor.visit_file(file);
    visitor.aliases
}

fn evaluate_query_tuple_lock(
    current: &BTreeSet<String>,
    baseline: &BTreeSet<String>,
) -> Vec<String> {
    let mut errors = Vec::new();
    let added: Vec<String> = current.difference(baseline).cloned().collect();
    if !added.is_empty() {
        errors.push(format!(
            "new ECS query-tuple/filter `type` alias is disallowed by default; inline short `Query<(...)>` types or use `#[derive(QueryData)]` / `#[derive(QueryFilter)]` (shrink-only baseline in {TUPLE_BASELINE_REL_PATH}):\n{}",
            added.join("\n")
        ));
    }
    let stale: Vec<String> = baseline.difference(current).cloned().collect();
    if !stale.is_empty() {
        errors.push(format!(
            "stale entries in {TUPLE_BASELINE_REL_PATH}; remove retired entries so the shrink-only baseline strictly shrinks:\n{}",
            stale.join("\n")
        ));
    }
    errors
}

fn validate_pipe_alias_entry(entry: &str) -> Result<(), String> {
    let Some((rel, alias)) = entry.split_once('|') else {
        return Err(format!("expected `<rel_path>|<AliasName>`, got `{entry}`"));
    };
    if !rel.starts_with("crates/")
        || !rel.ends_with(".rs")
        || alias.is_empty()
        || alias.contains('|')
    {
        return Err(format!("invalid query-tuple baseline entry `{entry}`"));
    }
    Ok(())
}

#[derive(Default)]
struct QueryTupleAliasVisitor {
    aliases: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for QueryTupleAliasVisitor {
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
        if is_ecs_query_tuple_or_filter_type(&item.ty) {
            self.aliases.insert(item.ident.to_string());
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

fn is_ecs_query_tuple_or_filter_type(ty: &Type) -> bool {
    match unwrap_type(ty) {
        Type::Path(_) => is_ecs_filter_wrapper(ty),
        Type::Tuple(tuple) => {
            if tuple.elems.is_empty() {
                return false;
            }
            if tuple.elems.iter().any(contains_ecs_filter_term) {
                return true;
            }
            tuple.elems.len() >= 2 && tuple.elems.iter().any(is_ecs_query_data_elem)
        }
        _ => false,
    }
}

fn unwrap_type(mut ty: &Type) -> &Type {
    loop {
        match ty {
            Type::Group(group) => ty = &group.elem,
            Type::Paren(paren) => ty = &paren.elem,
            _ => return ty,
        }
    }
}

fn is_ecs_filter_wrapper(ty: &Type) -> bool {
    let Type::Path(type_path) = unwrap_type(ty) else {
        return false;
    };
    if type_path.qself.is_some() {
        return false;
    }
    let Some(last) = type_path.path.segments.last() else {
        return false;
    };
    matches!(
        last.ident.to_string().as_str(),
        "Or" | "With" | "Without" | "Changed" | "Added" | "Allow"
    ) && matches!(last.arguments, PathArguments::AngleBracketed(_))
}

fn contains_ecs_filter_term(ty: &Type) -> bool {
    match unwrap_type(ty) {
        Type::Tuple(tuple) => tuple.elems.iter().any(contains_ecs_filter_term),
        other => is_ecs_filter_wrapper(other),
    }
}

fn is_ecs_query_data_elem(ty: &Type) -> bool {
    let inner = unwrap_option_inner(ty);
    match unwrap_type(inner) {
        Type::Reference(reference) => {
            reference.mutability.is_some() || is_component_path_ref(&reference.elem)
        }
        Type::Path(type_path) if type_path.qself.is_none() => {
            let Some(last) = type_path.path.segments.last() else {
                return false;
            };
            matches!(
                last.ident.to_string().as_str(),
                "Ref" | "Mut" | "Has" | "EntityRef" | "EntityMut" | "AnyOf"
            )
        }
        Type::Tuple(tuple) => tuple.elems.iter().any(is_ecs_query_data_elem),
        _ => false,
    }
}

fn unwrap_option_inner(ty: &Type) -> &Type {
    let Type::Path(type_path) = unwrap_type(ty) else {
        return ty;
    };
    if type_path.qself.is_some() {
        return ty;
    }
    let Some(last) = type_path.path.segments.last() else {
        return ty;
    };
    if last.ident != "Option" {
        return ty;
    }
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return ty;
    };
    if let Some(GenericArgument::Type(inner)) = args.args.first() {
        return inner;
    }
    ty
}

fn is_component_path_ref(ty: &Type) -> bool {
    let Type::Path(type_path) = unwrap_type(ty) else {
        return false;
    };
    if type_path.qself.is_some() {
        return false;
    }
    let Some(last) = type_path.path.segments.last() else {
        return false;
    };
    !matches!(
        last.ident.to_string().as_str(),
        "str"
            | "Path"
            | "OsStr"
            | "CStr"
            | "bool"
            | "char"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
            | "String"
    )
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
