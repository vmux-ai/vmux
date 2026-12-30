use std::collections::BTreeMap;

use syn::visit::{self, Visit};
use syn::{Expr, File, ImplItem, Item, ItemImpl, Stmt, TraitItem};

use super::support::ast::{
    expr_attrs, has_test_attr, impl_item_attrs, is_test_only_cfg, item_attrs, stmt_attrs,
    trait_item_attrs,
};
use super::support::workspace_index;

#[test]
fn production_sources_do_not_add_or_retain_stale_job_trait_impls() {
    let violations: Vec<String> = collect_workspace_job_trait_impls()
        .into_iter()
        .map(|((rel, trait_name), count)| {
            format!("{rel} (`impl {trait_name}`): found {count} production impl(s)")
        })
        .collect();

    assert!(
        violations.is_empty(),
        "production sources must not add `impl Job` / `impl IoJob` / `impl StorageJob` declarations (VMX-997); migrate async/blocking work to pure-ECS `WorkerTask` / `AsyncIoTask`:\n{}",
        violations.join("\n")
    );
}

#[test]
fn job_trait_detects_direct_qualified_generic_impls_and_ignores_tests_and_unrelated_traits() {
    let source = r#"
        struct Direct;
        impl Job for Direct {}

        struct Qualified;
        impl vmux_job::Job for Qualified {}

        struct Generic<T>(T);
        impl<T: Send> crate::ci::io::IoJob for Generic<T> {}
        impl<T> ::vmux_dx::storage_runtime::jobs::StorageJob for Generic<T> {}

        struct PlainStorage;
        impl StorageJob for PlainStorage {}

        struct BoundsOnly<J>(J);
        impl<J: StorageJob> Clone for BoundsOnly<J> {
            fn clone(&self) -> Self { unimplemented!() }
        }
        impl<J: IoJob> Job for BoundsOnly<J> {}

        mod nested {
            struct Inner;
            impl IoJob for Inner {}
        }

        fn with_local_impl() {
            struct Local;
            impl Job for Local {}
        }

        struct Job;
        impl Job {
            fn inherent() {}
        }
        impl Clone for Job {
            fn clone(&self) -> Self { Self }
        }

        trait OtherJob {}
        impl OtherJob for Direct {}

        #[cfg(test)]
        impl Job for Direct {}

        #[cfg(all(test, unix))]
        impl IoJob for Direct {}

        #[test]
        fn test_local() {
            struct InTest;
            impl StorageJob for InTest {}
        }

        #[cfg(test)]
        mod tests {
            struct TestJob;
            impl Job for TestJob {}
            impl IoJob for TestJob {}
            impl StorageJob for TestJob {}
        }
    "#;
    let parsed = syn::parse_file(source).expect("parse fixture");
    assert_eq!(
        count_job_trait_impls(&parsed),
        BTreeMap::from([
            ("IoJob".to_string(), 2),
            ("Job".to_string(), 4),
            ("StorageJob".to_string(), 2),
        ])
    );

    let test_only = syn::parse_file(
        r#"
        #![cfg(test)]
        struct WholeFileTest;
        impl Job for WholeFileTest {}
        impl IoJob for WholeFileTest {}
        impl StorageJob for WholeFileTest {}
        "#,
    )
    .expect("parse test-only file");
    assert!(count_job_trait_impls(&test_only).is_empty());

    let clean = syn::parse_file(
        r#"
        struct Worker;
        trait BackgroundJob {}
        impl BackgroundJob for Worker {}
        impl Worker {
            fn run(&self) {}
        }
        "#,
    )
    .expect("parse clean file");
    assert!(count_job_trait_impls(&clean).is_empty());
}

fn collect_workspace_job_trait_impls() -> BTreeMap<(String, String), usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            for (trait_name, count) in count_job_trait_impls(file) {
                if count > 0 {
                    counts.insert((meta.rel_path.clone(), trait_name), count);
                }
            }
        }
        counts
    })
}

fn count_job_trait_impls(file: &File) -> BTreeMap<String, usize> {
    let mut visitor = JobTraitVisitor::default();
    visitor.visit_file(file);
    visitor.counts
}

#[derive(Default)]
struct JobTraitVisitor {
    counts: BTreeMap<String, usize>,
}

impl<'ast> Visit<'ast> for JobTraitVisitor {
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

    fn visit_item_impl(&mut self, item_impl: &'ast ItemImpl) {
        if is_test_only_cfg(&item_impl.attrs) || has_test_attr(&item_impl.attrs) {
            return;
        }
        if let Some((None, trait_path, _)) = &item_impl.trait_
            && let Some(last) = trait_path.segments.last()
            && let Some(trait_name) = tracked_job_trait(&last.ident.to_string())
        {
            *self.counts.entry(trait_name.to_string()).or_insert(0) += 1;
        }
        visit::visit_item_impl(self, item_impl);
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
}

fn tracked_job_trait(ident: &str) -> Option<&'static str> {
    match ident {
        "Job" => Some("Job"),
        "IoJob" => Some("IoJob"),
        "StorageJob" => Some("StorageJob"),
        _ => None,
    }
}
