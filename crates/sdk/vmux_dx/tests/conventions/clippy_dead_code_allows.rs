use std::collections::BTreeMap;
use std::sync::OnceLock;

use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item, Meta, Stmt,
    Token, TraitItem, Variant,
};

use super::support::ast::{
    cfg_requires_test, expr_attrs, fn_arg_attrs, foreign_item_attrs, has_test_attr,
    impl_item_attrs, is_test_only_cfg, item_attrs, stmt_attrs, trait_item_attrs,
};
use super::support::ratchet::{
    assert_count_baseline_not_grown_vs_merge_base, evaluate_count_ratchet, parse_sorted_counts,
    read_baseline_file,
};
use super::support::workspace_index;

static WORKSPACE_ALLOWS: OnceLock<WorkspaceAllowCounts> = OnceLock::new();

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
    let baseline_path = workspace_index().root().join(CLIPPY_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{} must remain deleted; production sources are permanently locked at 0 `clippy::*` lint suppressions (VMX-1012)",
        baseline_path.display()
    );
    let current = &collect_workspace_allows().clippy;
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
    let baseline = parse_sorted_counts(
        &read_baseline_file(DEAD_CODE_BASELINE_REL_PATH),
        true,
        validate_src_path,
    )
    .expect("valid dead_code_allows.baseline");
    let current = &collect_workspace_allows().dead_code;
    let violations = evaluate_count_ratchet(
        current,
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
    let clippy_baseline_path = workspace_index().root().join(CLIPPY_BASELINE_REL_PATH);
    assert!(
        !clippy_baseline_path.exists(),
        "{} must remain deleted; clippy allows are permanently locked at 0 (VMX-1012)",
        clippy_baseline_path.display()
    );

    let current = assert_count_baseline_not_grown_vs_merge_base(
        DEAD_CODE_BASELINE_REL_PATH,
        true,
        true,
        validate_src_path,
    );
    assert!(
        current.is_empty(),
        "{DEAD_CODE_BASELINE_REL_PATH} is drained and permanently locked at 0; do not re-add entries (VMX-1012)"
    );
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

fn validate_src_path(path: &str) -> Result<(), String> {
    if !path.starts_with("crates/") || !path.contains("/src/") || !path.ends_with(".rs") {
        return Err(format!(
            "invalid baseline path `{path}` (expected `<crates/.../src/.../*.rs>`)"
        ));
    }
    Ok(())
}

fn collect_workspace_allows() -> &'static WorkspaceAllowCounts {
    WORKSPACE_ALLOWS.get_or_init(|| {
        workspace_index().with_parsed_files(|workspace| {
            let mut totals = WorkspaceAllowCounts::default();
            for (meta, file) in workspace.production_files() {
                if !meta.rel_path.contains("/src/") {
                    continue;
                }
                let counts = count_file_allows(file);
                if counts.clippy > 0 {
                    totals.clippy.insert(meta.rel_path.clone(), counts.clippy);
                }
                if counts.dead_code > 0 {
                    totals
                        .dead_code
                        .insert(meta.rel_path.clone(), counts.dead_code);
                }
            }
            totals
        })
    })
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
