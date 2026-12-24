use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, File, ForeignItem, ImplItem, Item, ItemType, Meta, PathArguments, Stmt, Token,
    TraitItem, Type,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/query_type_alias.baseline";

#[test]
fn production_sources_have_zero_query_type_aliases() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 `type ... = Query<...>` aliases (VMX-1025)",
        baseline_path.display()
    );
    let current = collect_workspace_query_type_aliases(&root);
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

fn collect_workspace_query_type_aliases(root: &Path) -> BTreeMap<String, usize> {
    let mut totals = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if !rel.contains("/src/") {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let count = count_file_query_type_aliases(&file);
        if count > 0 {
            totals.insert(rel, count);
        }
    });
    totals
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

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(n) => &n.attrs,
        Item::Enum(n) => &n.attrs,
        Item::ExternCrate(n) => &n.attrs,
        Item::Fn(n) => &n.attrs,
        Item::ForeignMod(n) => &n.attrs,
        Item::Impl(n) => &n.attrs,
        Item::Macro(n) => &n.attrs,
        Item::Mod(n) => &n.attrs,
        Item::Static(n) => &n.attrs,
        Item::Struct(n) => &n.attrs,
        Item::Trait(n) => &n.attrs,
        Item::TraitAlias(n) => &n.attrs,
        Item::Type(n) => &n.attrs,
        Item::Union(n) => &n.attrs,
        Item::Use(n) => &n.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(n) => &n.attrs,
        ImplItem::Fn(n) => &n.attrs,
        ImplItem::Type(n) => &n.attrs,
        ImplItem::Macro(n) => &n.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(n) => &n.attrs,
        TraitItem::Fn(n) => &n.attrs,
        TraitItem::Type(n) => &n.attrs,
        TraitItem::Macro(n) => &n.attrs,
        _ => &[],
    }
}

fn foreign_item_attrs(item: &ForeignItem) -> &[Attribute] {
    match item {
        ForeignItem::Fn(n) => &n.attrs,
        ForeignItem::Static(n) => &n.attrs,
        ForeignItem::Type(n) => &n.attrs,
        ForeignItem::Macro(n) => &n.attrs,
        _ => &[],
    }
}

fn expr_attrs(expr: &Expr) -> &[Attribute] {
    match expr {
        Expr::Array(n) => &n.attrs,
        Expr::Assign(n) => &n.attrs,
        Expr::Async(n) => &n.attrs,
        Expr::Await(n) => &n.attrs,
        Expr::Binary(n) => &n.attrs,
        Expr::Block(n) => &n.attrs,
        Expr::Break(n) => &n.attrs,
        Expr::Call(n) => &n.attrs,
        Expr::Cast(n) => &n.attrs,
        Expr::Closure(n) => &n.attrs,
        Expr::Const(n) => &n.attrs,
        Expr::Continue(n) => &n.attrs,
        Expr::Field(n) => &n.attrs,
        Expr::ForLoop(n) => &n.attrs,
        Expr::Group(n) => &n.attrs,
        Expr::If(n) => &n.attrs,
        Expr::Index(n) => &n.attrs,
        Expr::Let(n) => &n.attrs,
        Expr::Lit(n) => &n.attrs,
        Expr::Loop(n) => &n.attrs,
        Expr::Macro(n) => &n.attrs,
        Expr::Match(n) => &n.attrs,
        Expr::MethodCall(n) => &n.attrs,
        Expr::Paren(n) => &n.attrs,
        Expr::Path(n) => &n.attrs,
        Expr::Range(n) => &n.attrs,
        Expr::Reference(n) => &n.attrs,
        Expr::Repeat(n) => &n.attrs,
        Expr::Return(n) => &n.attrs,
        Expr::Struct(n) => &n.attrs,
        Expr::Try(n) => &n.attrs,
        Expr::TryBlock(n) => &n.attrs,
        Expr::Tuple(n) => &n.attrs,
        Expr::Unary(n) => &n.attrs,
        Expr::Unsafe(n) => &n.attrs,
        Expr::While(n) => &n.attrs,
        Expr::Yield(n) => &n.attrs,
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
