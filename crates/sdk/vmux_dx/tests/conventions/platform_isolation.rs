use std::collections::BTreeMap;
use std::path::Path;

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprLit, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item,
    Lit, Macro, Meta, Stmt, Token, TraitItem, Variant,
};

use super::support::ast::{
    cfg_requires_test, expr_attrs, fn_arg_attrs, foreign_item_attrs, has_test_attr,
    impl_item_attrs, is_platform_or_ffi_path, is_test_only_cfg, item_attrs, stmt_attrs,
    trait_item_attrs,
};
use super::support::workspace_index;

#[test]
fn production_sources_do_not_add_inline_os_cfg_outside_platform_or_ffi() {
    let violations: Vec<String> = collect_workspace_os_cfg_sites()
        .into_iter()
        .map(|(rel, count)| format!("{rel}: found {count} inline desktop/host OS cfg site(s)"))
        .collect();

    assert!(
        violations.is_empty(),
        "new inline desktop/host OS cfg gating outside src/platform/ or src/ffi/ is forbidden (VMX-973); isolate OS-specific code behind src/platform/ or src/ffi/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn platform_isolation_detects_desktop_os_cfgs_and_ignores_mobile_wasm_and_tests() {
    let flagged_source = r#"
        #![cfg(target_os = "macos")]

        #[cfg(target_os = "linux")]
        fn linux_only() {}

        #[cfg(target_os = "windows")]
        fn windows_only() {}

        #[cfg(unix)]
        fn unix_only() {}

        #[cfg(windows)]
        fn win_flag() {}

        #[cfg(target_family = "unix")]
        fn unix_family() {}

        #[cfg(target_family = "windows")]
        fn win_family() {}

        #[cfg(all(feature = "host", not(unix)))]
        fn non_unix_host() {}

        #[cfg(any(target_os = "ios", target_os = "macos"))]
        fn apple_only() {}

        #[cfg(any(target_os = "macos", test))]
        fn macos_or_test() {}

        #[cfg_attr(target_os = "linux", allow(dead_code))]
        fn linux_attr() {}

        #[cfg_attr(feature = "host", cfg(unix))]
        fn nested_cfg_attr() {}

        fn runtime_checks() -> bool {
            let a = cfg!(target_os = "macos");
            let b = cfg!(windows);
            let c = cfg!(target_family = "unix");
            let _ = format!("{}", cfg!(target_os = "linux"));
            a || b || c
        }
    "#;
    let flagged_file = syn::parse_file(flagged_source).expect("parse flagged fixture");
    assert_eq!(count_desktop_os_cfgs(&flagged_file), 16);

    let clean_source = r#"
        #[cfg(target_os = "ios")]
        fn ios_only() {}

        #[cfg(target_os = "android")]
        fn android_only() {}

        #[cfg(target_arch = "wasm32")]
        fn wasm_arch() {}

        #[cfg(target_family = "wasm")]
        fn wasm_family() {}

        #[cfg(all(feature = "host", not(target_os = "ios")))]
        fn non_ios_host() {}

        fn safe_checks() -> bool {
            let a = cfg!(any(target_os = "ios", target_os = "android"));
            let b = cfg!(target_family = "wasm");
            let c = cfg!(debug_assertions);
            let d = cfg!(test);
            #[cfg(test)]
            let _ = cfg!(unix);
            a || b || c || d
        }

        #[cfg_attr(all(test, unix), allow(dead_code))]
        fn test_attr_only() {}

        #[cfg(all(test, target_os = "macos"))]
        fn macos_test_helper() {}

        #[test]
        fn unit_test() {
            assert!(cfg!(unix) || cfg!(windows));
        }

        #[cfg(test)]
        mod tests {
            #[cfg(target_os = "macos")]
            fn inside_test_mod() {
                let _ = cfg!(target_os = "linux");
            }
        }
    "#;
    let clean_file = syn::parse_file(clean_source).expect("parse clean fixture");
    assert_eq!(count_desktop_os_cfgs(&clean_file), 0);

    let test_only_file = syn::parse_file(
        r#"
        #![cfg(test)]

        #[cfg(unix)]
        fn whole_file_is_test() {}
        "#,
    )
    .expect("parse test-only file");
    assert_eq!(count_desktop_os_cfgs(&test_only_file), 0);
}

#[test]
fn platform_isolation_exempts_platform_and_ffi_paths() {
    assert!(is_platform_or_ffi_path(Path::new(
        "crates/sdk/vmux_dx/src/platform.rs"
    )));
    assert!(is_platform_or_ffi_path(Path::new(
        "crates/sdk/vmux_dx/src/platform/macos.rs"
    )));
    assert!(is_platform_or_ffi_path(Path::new(
        "crates/product/app/vmux_desktop/src/platform/macos/window.rs"
    )));
    assert!(is_platform_or_ffi_path(Path::new(
        "crates/sdk/demo/src/ffi.rs"
    )));
    assert!(is_platform_or_ffi_path(Path::new(
        "crates/sdk/demo/src/ffi/bindings.rs"
    )));

    assert!(!is_platform_or_ffi_path(Path::new(
        "crates/sdk/demo/src/lib.rs"
    )));
    assert!(!is_platform_or_ffi_path(Path::new(
        "crates/sdk/demo/src/nested/platform.rs"
    )));
    assert!(!is_platform_or_ffi_path(Path::new(
        "crates/sdk/demo/src/platform_helpers.rs"
    )));
    assert!(!is_platform_or_ffi_path(Path::new(
        "crates/sdk/demo/src/driver/macos.rs"
    )));
}

fn collect_workspace_os_cfg_sites() -> BTreeMap<String, usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut counts = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            if is_platform_or_ffi_path(Path::new(&meta.rel_path)) {
                continue;
            }
            let count = count_desktop_os_cfgs(file);
            if count > 0 {
                counts.insert(meta.rel_path.clone(), count);
            }
        }
        counts
    })
}

fn count_desktop_os_cfgs(file: &File) -> usize {
    let mut visitor = DesktopOsCfgVisitor { count: 0 };
    visitor.visit_file(file);
    visitor.count
}

struct DesktopOsCfgVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for DesktopOsCfgVisitor {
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
        if attr_meta_references_desktop_os(&attr.meta) {
            self.count += 1;
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let Some(ident) = mac.path.segments.last().map(|segment| &segment.ident) else {
            return;
        };
        if ident == "cfg" {
            if tokens_reference_desktop_os(mac.tokens.clone()) {
                self.count += 1;
            }
            return;
        }
        if matches!(
            ident.to_string().as_str(),
            "quote" | "quote_spanned" | "stringify"
        ) {
            return;
        }
        self.count += count_nested_cfg_macros(mac.tokens.clone());
    }
}

fn count_nested_cfg_macros(stream: TokenStream) -> usize {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut count = 0;
    let mut index = 0;
    while index < tokens.len() {
        if let TokenTree::Ident(ident) = &tokens[index]
            && ident == "cfg"
            && let Some(TokenTree::Punct(punct)) = tokens.get(index + 1)
            && punct.as_char() == '!'
            && let Some(TokenTree::Group(group)) = tokens.get(index + 2)
        {
            if tokens_reference_desktop_os(group.stream()) {
                count += 1;
            }
            index += 3;
            continue;
        }
        if let TokenTree::Group(group) = &tokens[index] {
            count += count_nested_cfg_macros(group.stream());
        }
        index += 1;
    }
    count
}

fn tokens_reference_desktop_os(tokens: TokenStream) -> bool {
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(tokens) else {
        return false;
    };
    items.iter().any(meta_references_desktop_os)
}

fn attr_meta_references_desktop_os(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    let Ok(items) = parser.parse2(list.tokens.clone()) else {
        return false;
    };
    if list.path.is_ident("cfg") {
        if items.len() == 1 && cfg_requires_test(&items[0]) {
            return false;
        }
        return items.iter().any(meta_references_desktop_os);
    }
    if list.path.is_ident("cfg_attr") {
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return meta_references_desktop_os(condition)
            || items.iter().skip(1).any(attr_meta_references_desktop_os);
    }
    false
}

fn meta_references_desktop_os(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("unix") || path.is_ident("windows"),
        Meta::NameValue(nv) => {
            let Expr::Lit(ExprLit {
                lit: Lit::Str(lit), ..
            }) = &nv.value
            else {
                return false;
            };
            let value = lit.value();
            if nv.path.is_ident("target_os") {
                return matches!(value.as_str(), "macos" | "linux" | "windows");
            }
            if nv.path.is_ident("target_family") {
                return matches!(value.as_str(), "unix" | "windows");
            }
            false
        }
        Meta::List(list) => {
            if !list.path.is_ident("all")
                && !list.path.is_ident("any")
                && !list.path.is_ident("not")
            {
                return false;
            }
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let Ok(items) = parser.parse2(list.tokens.clone()) else {
                return false;
            };
            items.iter().any(meta_references_desktop_os)
        }
    }
}
