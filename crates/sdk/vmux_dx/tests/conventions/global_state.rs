use std::collections::BTreeMap;

use syn::visit::{self, Visit};
use syn::{
    Arm, Expr, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item, ItemStatic, Macro,
    PathSegment, Stmt, TraitItem, Variant,
};

use super::support::ast::{
    expr_attrs, fn_arg_attrs, foreign_item_attrs, has_test_attr, impl_item_attrs, is_test_only_cfg,
    item_attrs, stmt_attrs, trait_item_attrs,
};
use super::support::workspace_index;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GlobalStateKind {
    MutableStatic,
    ThreadLocal,
}

impl GlobalStateKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::MutableStatic => "mutable_static",
            Self::ThreadLocal => "thread_local",
        }
    }
}

#[test]
fn production_sources_do_not_add_global_mutable_state() {
    let violations: Vec<String> = collect_workspace_global_state()
        .into_iter()
        .map(|((rel, kind), count)| {
            format!(
                "{rel} [{}]: found {count} global mutable state item(s)",
                kind.as_str()
            )
        })
        .collect();

    assert!(
        violations.is_empty(),
        "new global mutable state (`thread_local!` or `static` holding Mutex/RwLock/RefCell/HashMap/HashSet/BTreeMap/BTreeSet/TokioRuntime/BlockingPool) is forbidden (VMX-987); store canonical state in Bevy Resources/Components:\n{}",
        violations.join("\n")
    );
}

#[test]
fn global_state_detects_thread_local_and_mutable_statics_and_ignores_clean_and_tests() {
    let flagged_source = r#"
        use std::cell::RefCell;
        use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
        use std::sync::{LazyLock, Mutex, OnceLock, RwLock};

        thread_local! {
            static LOCAL_CACHE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        }

        std::thread_local! {
            static SECOND_LOCAL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        }

        static CACHE: LazyLock<Mutex<HashMap<String, usize>>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));

        static RUNTIME: OnceLock<TokioRuntime> = OnceLock::new();

        static POOL: LazyLock<BlockingPool> = LazyLock::new(|| BlockingPool::new());

        static TREE: LazyLock<RwLock<BTreeMap<u32, BTreeSet<u32>>>> =
            LazyLock::new(|| RwLock::new(BTreeMap::new()));

        static SET: OnceLock<HashSet<String>> = OnceLock::new();

        fn local_static() {
            static INNER: LazyLock<RefCell<u32>> = LazyLock::new(|| RefCell::new(0));
            let _ = &INNER;
        }
    "#;
    let flagged = syn::parse_file(flagged_source).expect("parse flagged fixture");
    assert_eq!(
        count_global_state(&flagged),
        BTreeMap::from([
            (GlobalStateKind::MutableStatic, 6),
            (GlobalStateKind::ThreadLocal, 2),
        ])
    );

    let clean_source = r#"
        use std::sync::OnceLock;
        use std::sync::atomic::AtomicUsize;

        static LABEL: &str = "vmux";
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        static CONFIG: OnceLock<String> = OnceLock::new();

        #[cfg(test)]
        static TEST_STATE: OnceLock<std::sync::Mutex<u32>> = OnceLock::new();

        #[test]
        fn unit_test() {
            thread_local! {
                static TEST_LOCAL: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
            }
        }

        #[cfg(test)]
        mod tests {
            use std::collections::HashMap;
            use std::sync::{LazyLock, Mutex};

            thread_local! {
                static IN_TEST_MOD: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
            }

            static TEST_MAP: LazyLock<Mutex<HashMap<u8, u8>>> =
                LazyLock::new(|| Mutex::new(HashMap::new()));
        }
    "#;
    let clean = syn::parse_file(clean_source).expect("parse clean fixture");
    assert!(count_global_state(&clean).is_empty());

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        thread_local! {
            static WHOLE_FILE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
        }
        "#,
    )
    .expect("parse test-only file");
    assert!(count_global_state(&test_only_file).is_empty());
}

fn collect_workspace_global_state() -> BTreeMap<(String, GlobalStateKind), usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            for (kind, count) in count_global_state(file) {
                if count > 0 {
                    counts.insert((meta.rel_path.clone(), kind), count);
                }
            }
        }
        counts
    })
}

fn count_global_state(file: &File) -> BTreeMap<GlobalStateKind, usize> {
    let mut visitor = GlobalStateVisitor::default();
    visitor.visit_file(file);
    visitor.counts
}

#[derive(Default)]
struct GlobalStateVisitor {
    counts: BTreeMap<GlobalStateKind, usize>,
}

impl GlobalStateVisitor {
    fn record(&mut self, kind: GlobalStateKind) {
        *self.counts.entry(kind).or_insert(0) += 1;
    }
}

impl<'ast> Visit<'ast> for GlobalStateVisitor {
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

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        if is_test_only_cfg(&item.attrs) || has_test_attr(&item.attrs) {
            return;
        }
        let mut type_check = MutableStateTypeVisitor { found: false };
        type_check.visit_type(&item.ty);
        if type_check.found {
            self.record(GlobalStateKind::MutableStatic);
        }
        visit::visit_item_static(self, item);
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

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "thread_local")
        {
            self.record(GlobalStateKind::ThreadLocal);
        }
    }
}

struct MutableStateTypeVisitor {
    found: bool,
}

impl<'ast> Visit<'ast> for MutableStateTypeVisitor {
    fn visit_path_segment(&mut self, segment: &'ast PathSegment) {
        if matches!(
            segment.ident.to_string().as_str(),
            "Mutex"
                | "RwLock"
                | "RefCell"
                | "HashMap"
                | "HashSet"
                | "BTreeMap"
                | "BTreeSet"
                | "TokioRuntime"
                | "BlockingPool"
        ) {
            self.found = true;
        }
        visit::visit_path_segment(self, segment);
    }
}
