use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item, Meta, Stmt,
    Token, TraitItem, Variant,
};

use super::Workspace;

const CLIPPY_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/clippy_allows.baseline";
const DEAD_CODE_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/dead_code_allows.baseline";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FileAllowCounts {
    clippy: usize,
    dead_code: usize,
}

#[derive(Default)]
struct WorkspaceAllowCounts {
    clippy: BTreeMap<String, usize>,
    dead_code: BTreeMap<String, usize>,
}

#[test]
fn production_sources_do_not_add_or_retain_stale_clippy_allows() {
    let root = Workspace::current().0;
    let baseline_path = root.join(CLIPPY_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 `clippy::*` lint suppressions (VMX-1012)",
        baseline_path.display()
    );
    let current = collect_workspace_allows(&root).clippy;
    let violations: Vec<String> = current
        .iter()
        .map(|(rel, count)| {
            format!(
                "{rel}: found {count} production `#[allow(clippy::...)]` / `#[expect(clippy::...)]` suppression(s)"
            )
        })
        .collect();

    assert!(
        current.is_empty(),
        "production sources in crates/**/src/ are permanently locked at 0 `clippy::*` lint suppressions (VMX-1012):\n{}",
        violations.join("\n")
    );
}

#[test]
fn production_sources_do_not_add_or_retain_stale_dead_code_allows() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root, DEAD_CODE_BASELINE_REL_PATH);
    let current = collect_workspace_allows(&root).dead_code;
    let violations = evaluate_source_ratchet(
        &current,
        &baseline,
        "production `dead_code` / `unused*` suppression(s)",
        DEAD_CODE_BASELINE_REL_PATH,
    );

    assert!(
        violations.is_empty(),
        "production sources in crates/**/src/ must not add new `dead_code` / `unused*` suppressions or retain stale entries in {DEAD_CODE_BASELINE_REL_PATH} (VMX-1012):\n{}",
        violations.join("\n")
    );
}

#[test]
fn clippy_and_dead_code_baselines_are_sorted_valid_and_do_not_grow() {
    let root = Workspace::current().0;
    let clippy_baseline_path = root.join(CLIPPY_BASELINE_REL_PATH);
    assert!(
        !clippy_baseline_path.exists(),
        "{} must remain deleted; clippy allows are permanently locked at 0 (VMX-1012)",
        clippy_baseline_path.display()
    );

    let rel_path = DEAD_CODE_BASELINE_REL_PATH;
    let current = read_baseline(&root, rel_path);
    assert!(
        current.is_empty(),
        "{rel_path} is drained and permanently locked at 0; do not re-add entries (VMX-1012)"
    );
    if let Some(base_text) = load_base_file(&root, rel_path) {
        let base = parse_baseline(&base_text)
            .unwrap_or_else(|error| panic!("valid base {rel_path}: {error}"));
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {rel_path}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn clippy_and_dead_code_allows_detect_production_suppressions_and_ignore_tests_abi_and_literals() {
    let source = r##"
        #![allow(clippy::too_many_arguments, clippy::type_complexity)]
        #![cfg_attr(not(feature = "host"), allow(dead_code))]

        #[allow(clippy::too_many_arguments)]
        #[expect(clippy::unused_self, reason = "legacy")]
        fn clippy_suppressed() {
            let _ = "#[allow(dead_code)]";
            let _ = "#[allow(clippy::too_many_arguments)]";
        }

        #[allow(dead_code)]
        #[allow(unused_variables)]
        #[expect(unused_imports)]
        #[allow(unused)]
        #[allow(dead_code, unused_mut)]
        fn dead_code_suppressed() {}

        #[allow(non_snake_case)]
        #[allow(unsafe_code)]
        #[deny(dead_code)]
        #[warn(clippy::too_many_arguments)]
        fn ignored_attrs() {}

        #[cfg_attr(test, allow(dead_code))]
        #[cfg_attr(all(test, unix), expect(clippy::too_many_arguments))]
        struct TestOnlyCfgAttr;

        #[cfg(test)]
        #[allow(dead_code, clippy::too_many_arguments)]
        struct TestOnlyStruct;

        #[test]
        #[allow(unused_variables)]
        fn unit_test() {
            #[allow(dead_code)]
            let _x = 1;
        }

        #[cfg(test)]
        mod tests {
            #![allow(dead_code, clippy::type_complexity)]

            #[allow(unused_variables)]
            fn in_test_mod() {}
        }
    "##;
    let parsed = syn::parse_file(source).expect("parse fixture");
    assert_eq!(
        count_file_allows(&parsed),
        FileAllowCounts {
            clippy: 4,
            dead_code: 7,
        }
    );

    let test_only = syn::parse_file(
        "#![cfg(test)]\n#![allow(dead_code, clippy::too_many_arguments)]\nfn t() {}",
    )
    .expect("parse test-only file");
    assert_eq!(count_file_allows(&test_only), FileAllowCounts::default());
}

#[test]
fn clippy_and_dead_code_ratchet_rejects_new_stale_and_baseline_growth_and_allows_shrink() {
    let baseline = parse_baseline(
        "# header comment\n\
         \n\
         crates/product/vmux_a/src/f.rs|2\n\
         crates/sdk/vmux_b/src/g.rs|1\n",
    )
    .expect("valid baseline");

    assert!(evaluate_source_ratchet(&baseline, &baseline, "suppression(s)", "b").is_empty());

    let grown = BTreeMap::from([
        ("crates/product/vmux_a/src/f.rs".to_string(), 3),
        ("crates/sdk/vmux_b/src/g.rs".to_string(), 1),
        ("crates/sdk/vmux_c/src/h.rs".to_string(), 1),
    ]);
    let grown_violations = evaluate_source_ratchet(&grown, &baseline, "suppression(s)", "b");
    assert_eq!(grown_violations.len(), 2);
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/product/vmux_a/src/f.rs") && v.contains("3"))
    );
    assert!(
        grown_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_c/src/h.rs") && v.contains("baseline allows 0"))
    );

    let shrunk_source = BTreeMap::from([("crates/product/vmux_a/src/f.rs".to_string(), 1)]);
    let stale_violations =
        evaluate_source_ratchet(&shrunk_source, &baseline, "suppression(s)", "b");
    assert_eq!(stale_violations.len(), 2);
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/product/vmux_a/src/f.rs") && v.contains("stale"))
    );
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("crates/sdk/vmux_b/src/g.rs") && v.contains("stale"))
    );

    let shrunk_baseline =
        parse_baseline("crates/product/vmux_a/src/f.rs|1\n").expect("valid shrunk baseline");
    assert!(
        evaluate_source_ratchet(&shrunk_source, &shrunk_baseline, "suppression(s)", "b").is_empty()
    );
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let promoted_baseline = parse_baseline(
        "crates/sdk/vmux_a/src/f.rs|2\n\
         crates/sdk/vmux_b/src/g.rs|1\n",
    )
    .expect("valid promoted baseline");
    assert!(evaluate_baseline_growth(&promoted_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/product/vmux_a/src/f.rs|3\n\
         crates/sdk/vmux_b/src/g.rs|1\n\
         crates/sdk/vmux_c/src/h.rs|1\n",
    )
    .expect("valid grown baseline");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    assert!(
        parse_baseline("crates/sdk/vmux_b/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(
        parse_baseline("crates/sdk/vmux_a/src/a.rs|1\ncrates/sdk/vmux_a/src/a.rs|1\n").is_err()
    );
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs|0\n").is_err());
    assert!(parse_baseline("patches/foo/src/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/tests/a.rs|1\n").is_err());
    assert!(parse_baseline("crates/sdk/vmux_a/src/a.rs\n").is_err());
}

fn read_baseline(root: &Path, rel_path: &str) -> BTreeMap<String, usize> {
    let path = root.join(rel_path);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_baseline(&text).unwrap_or_else(|error| panic!("valid {rel_path}: {error}"))
}

fn collect_workspace_allows(root: &Path) -> WorkspaceAllowCounts {
    let mut totals = WorkspaceAllowCounts::default();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if !rel.contains("/src/") {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let counts = count_file_allows(&file);
        if counts.clippy > 0 {
            totals.clippy.insert(rel.clone(), counts.clippy);
        }
        if counts.dead_code > 0 {
            totals.dead_code.insert(rel, counts.dead_code);
        }
    });
    totals
}

fn count_file_allows(file: &File) -> FileAllowCounts {
    let mut visitor = AllowVisitor::default();
    visitor.visit_file(file);
    visitor.counts
}

#[derive(Default)]
struct AllowVisitor {
    counts: FileAllowCounts,
}

impl<'ast> Visit<'ast> for AllowVisitor {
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
        let attrs = match arg {
            FnArg::Receiver(receiver) => receiver.attrs.as_slice(),
            FnArg::Typed(typed) => typed.attrs.as_slice(),
        };
        if !is_test_only_cfg(attrs) {
            visit::visit_fn_arg(self, arg);
        }
    }

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        collect_allows_from_meta(&attr.meta, &mut self.counts);
    }
}

fn collect_allows_from_meta(meta: &Meta, counts: &mut FileAllowCounts) {
    let Meta::List(list) = meta else {
        return;
    };
    let Some(last) = list.path.segments.last() else {
        return;
    };
    let name = last.ident.to_string();
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return;
    };
    if name == "cfg_attr" {
        if items.first().is_some_and(cfg_requires_test) {
            return;
        }
        for nested in items.iter().skip(1) {
            collect_allows_from_meta(nested, counts);
        }
        return;
    }
    if !matches!(name.as_str(), "allow" | "expect") {
        return;
    }
    for item in items {
        let Meta::Path(path) = item else {
            continue;
        };
        if path.segments.len() >= 2 && path.segments[0].ident == "clippy" {
            counts.clippy += 1;
        } else if path.segments.len() == 1 {
            let lint = path.segments[0].ident.to_string();
            if lint == "dead_code" || lint == "unused" || lint.starts_with("unused_") {
                counts.dead_code += 1;
            }
        }
    }
}

fn evaluate_source_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
    label: &str,
    baseline_rel_path: &str,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let allowed = baseline.get(rel).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{rel}: found {count} {label}, baseline allows {allowed}"
            ));
        }
    }
    for (rel, &allowed) in baseline {
        let actual = current.get(rel).copied().unwrap_or(0);
        if actual < allowed {
            if actual == 0 {
                violations.push(format!(
                    "{rel}: stale baseline entry (baseline allows {allowed}, source has 0); remove from {baseline_rel_path}"
                ));
            } else {
                violations.push(format!(
                    "{rel}: stale baseline count (baseline allows {allowed}, source has {actual}); ratchet down to {actual} in {baseline_rel_path}"
                ));
            }
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        match lookup_base_entry(rel, current, base) {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(base_count) if count > base_count => violations.push(format!(
                "{rel}: baseline count increased from {base_count} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn lookup_base_entry(
    rel: &str,
    current: &BTreeMap<String, usize>,
    base: &BTreeMap<String, usize>,
) -> Option<usize> {
    if let Some(&count) = base.get(rel) {
        return Some(count);
    }
    let rest = rel.strip_prefix("crates/sdk/")?;
    for old_prefix in ["crates/product/", "crates/product/feature/"] {
        let old_key = format!("{old_prefix}{rest}");
        if !current.contains_key(&old_key)
            && let Some(&count) = base.get(&old_key)
        {
            return Some(count);
        }
    }
    None
}

fn parse_baseline(content: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_no = index + 1;
        let Some((path, count_str)) = line.split_once('|') else {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<path>|<count>`)"
            ));
        };
        if path.is_empty()
            || !path.starts_with("crates/")
            || !path.contains("/src/")
            || !path.ends_with(".rs")
            || count_str.contains('|')
        {
            return Err(format!(
                "line {line_no}: invalid baseline entry `{line}` (expected `<crates/.../src/.../*.rs>|<count>`)"
            ));
        }
        let count: usize = count_str
            .parse()
            .map_err(|_| format!("line {line_no}: invalid count `{count_str}` in `{line}`"))?;
        if count == 0 {
            return Err(format!(
                "line {line_no}: baseline count must be > 0 for `{path}`"
            ));
        }
        if let Some(prev) = previous
            && path <= prev
        {
            return Err(format!(
                "line {line_no}: baseline must be strictly sorted and deduplicated (`{path}` after `{prev}`)"
            ));
        }
        previous = Some(path);
        entries.insert(path.to_string(), count);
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
