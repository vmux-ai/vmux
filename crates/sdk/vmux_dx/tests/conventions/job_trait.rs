use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, File, ImplItem, Item, ItemImpl, Meta, Stmt, Token, TraitItem};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/job_trait.baseline";

#[test]
fn production_sources_do_not_add_or_retain_stale_job_trait_impls() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let baseline = parse_baseline(&baseline_text).expect("valid job_trait.baseline");
    let current = collect_workspace_job_trait_impls(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "production sources must not add new `impl Job` / `impl IoJob` / `impl StorageJob` declarations or retain stale entries in {BASELINE_REL_PATH} (VMX-997); migrate async/blocking work to pure-ECS `BlockingTask` / `IoTask`:\n{}",
        violations.join("\n")
    );
}

#[test]
fn job_trait_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", baseline_path.display()));
    let current = parse_baseline(&current_text).expect("valid job_trait.baseline");
    assert!(
        current.is_empty(),
        "{BASELINE_REL_PATH} is permanently locked at 0 entries (VMX-997)"
    );

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base job_trait.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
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

#[test]
fn job_trait_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink_and_promotion() {
    let baseline = parse_baseline(
        "crates/product/vmux_a/src/f.rs|IoJob|1\n\
         crates/product/vmux_a/src/f.rs|Job|2\n\
         crates/sdk/vmux_b/src/g.rs|StorageJob|1\n",
    )
    .expect("valid baseline");

    assert!(evaluate_source_ratchet(&baseline, &baseline).is_empty());

    let grown = BTreeMap::from([
        (
            (
                "crates/product/vmux_a/src/f.rs".to_string(),
                "IoJob".to_string(),
            ),
            1,
        ),
        (
            (
                "crates/product/vmux_a/src/f.rs".to_string(),
                "Job".to_string(),
            ),
            3,
        ),
        (
            (
                "crates/sdk/vmux_b/src/g.rs".to_string(),
                "StorageJob".to_string(),
            ),
            1,
        ),
        (
            ("crates/sdk/vmux_c/src/h.rs".to_string(), "Job".to_string()),
            1,
        ),
    ]);
    let grown_violations = evaluate_source_ratchet(&grown, &baseline);
    assert_eq!(grown_violations.len(), 2);
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/product/vmux_a/src/f.rs") && v.contains("Job"))
    );
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_c/src/h.rs") && v.contains("baseline allows 0"))
    );

    let shrunk_source = BTreeMap::from([
        (
            (
                "crates/product/vmux_a/src/f.rs".to_string(),
                "IoJob".to_string(),
            ),
            1,
        ),
        (
            (
                "crates/product/vmux_a/src/f.rs".to_string(),
                "Job".to_string(),
            ),
            1,
        ),
    ]);
    let stale_violations = evaluate_source_ratchet(&shrunk_source, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(stale_violations.iter().all(|v| v.contains("stale")));

    let shrunk_baseline = parse_baseline(
        "crates/product/vmux_a/src/f.rs|IoJob|1\n\
         crates/product/vmux_a/src/f.rs|Job|1\n",
    )
    .expect("valid shrunk baseline");
    assert!(evaluate_source_ratchet(&shrunk_source, &shrunk_baseline).is_empty());
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/product/vmux_a/src/f.rs|IoJob|1\n\
         crates/product/vmux_a/src/f.rs|Job|3\n\
         crates/sdk/vmux_b/src/g.rs|StorageJob|1\n\
         crates/sdk/vmux_c/src/h.rs|Job|1\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    let promoted = parse_baseline(
        "crates/sdk/vmux_a/src/f.rs|IoJob|1\n\
         crates/sdk/vmux_a/src/f.rs|Job|1\n\
         crates/sdk/vmux_b/src/g.rs|StorageJob|1\n",
    )
    .expect("valid promoted");
    assert!(evaluate_baseline_growth(&promoted, &baseline).is_empty());

    let promoted_grown = parse_baseline(
        "crates/sdk/vmux_a/src/f.rs|IoJob|1\n\
         crates/sdk/vmux_a/src/f.rs|Job|3\n\
         crates/sdk/vmux_b/src/g.rs|StorageJob|1\n",
    )
    .expect("valid promoted grown");
    assert_eq!(
        evaluate_baseline_growth(&promoted_grown, &baseline).len(),
        1
    );

    let promoted_duplicated = parse_baseline(
        "crates/product/vmux_a/src/f.rs|IoJob|1\n\
         crates/product/vmux_a/src/f.rs|Job|2\n\
         crates/sdk/vmux_a/src/f.rs|Job|2\n\
         crates/sdk/vmux_b/src/g.rs|StorageJob|1\n",
    )
    .expect("valid promoted duplicated");
    assert_eq!(
        evaluate_baseline_growth(&promoted_duplicated, &baseline).len(),
        1
    );
}

#[test]
fn job_trait_baseline_parser_rejects_invalid_and_unsorted_entries() {
    assert!(
        parse_baseline("crates/sdk/vmux_b/src/a.rs|Job|1\ncrates/sdk/vmux_a/src/a.rs|Job|1\n")
            .is_err()
    );
    assert!(
        parse_baseline("crates/sdk/vmux_a/src/a.rs|Job|1\ncrates/sdk/vmux_a/src/a.rs|IoJob|1\n")
            .is_err()
    );
    assert!(
        parse_baseline("crates/sdk/vmux_a/src/a.rs|Job|1\ncrates/sdk/vmux_a/src/a.rs|Job|1\n")
            .is_err()
    );
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|Job|0\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|OtherJob|1\n").is_err());
    assert!(parse_baseline("website/src/a.rs|Job|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|Job\n").is_err());
}

fn collect_workspace_job_trait_impls(root: &Path) -> BTreeMap<(String, String), usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        for (trait_name, count) in count_job_trait_impls(&file) {
            if count > 0 {
                counts.insert((rel.clone(), trait_name), count);
            }
        }
    });
    counts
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
}

fn tracked_job_trait(ident: &str) -> Option<&'static str> {
    match ident {
        "Job" => Some("Job"),
        "IoJob" => Some("IoJob"),
        "StorageJob" => Some("StorageJob"),
        _ => None,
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
                "{} (`impl {}`): found {count} production impl(s), baseline allows {allowed}",
                key.0, key.1
            ));
        }
    }
    for (key, &allowed) in baseline {
        let actual = current.get(key).copied().unwrap_or(0);
        if actual < allowed {
            if actual == 0 {
                violations.push(format!(
                    "{} (`impl {}`): stale baseline entry (baseline allows {allowed}, source has 0); remove from {BASELINE_REL_PATH}",
                    key.0, key.1
                ));
            } else {
                violations.push(format!(
                    "{} (`impl {}`): stale baseline count (baseline allows {allowed}, source has {actual}); ratchet down to {actual} in {BASELINE_REL_PATH}",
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
                "{} (`impl {}`): new baseline entry (count {count})",
                key.0, key.1
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{} (`impl {}`): baseline count increased from {base_count} to {count}",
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
    let mut previous: Option<(&str, &str)> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line_no = index + 1;
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3
            || !parts[0].starts_with("crates/")
            || !parts[0].ends_with(".rs")
            || tracked_job_trait(parts[1]).is_none()
        {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<crates/.../*.rs>|<Job|IoJob|StorageJob>|<count>`)"
            ));
        }
        let count: usize = parts[2]
            .parse()
            .map_err(|_| format!("line {line_no}: invalid count `{}` in `{line}`", parts[2]))?;
        if count == 0 {
            return Err(format!(
                "line {line_no}: baseline count must be > 0 for `{}|{}`",
                parts[0], parts[1]
            ));
        }
        let order_key = (parts[0], parts[1]);
        if let Some(prev) = previous
            && order_key <= prev
        {
            return Err(format!(
                "line {line_no}: baseline must be strictly sorted and deduplicated (`{}|{}` after `{}|{}`)",
                parts[0], parts[1], prev.0, prev.1
            ));
        }
        previous = Some(order_key);
        entries.insert((parts[0].to_string(), parts[1].to_string()), count);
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
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).ok())
        .flatten()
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
