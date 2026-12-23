use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprLit, Field, FieldValue, File, FnArg, ForeignItem, ImplItem, Item,
    Lit, Macro, Meta, Stmt, Token, TraitItem, Variant,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/platform_isolation.baseline";

#[test]
fn production_sources_do_not_add_inline_os_cfg_outside_platform_or_ffi() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid platform_isolation.baseline");
    let current = collect_workspace_os_cfg_sites(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "new inline desktop/host OS cfg gating outside src/platform/ or src/ffi/ is forbidden (VMX-973); isolate OS-specific code behind src/platform/ or src/ffi/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn platform_isolation_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid platform_isolation.baseline");
    assert!(
        current.is_empty(),
        "{BASELINE_REL_PATH} is permanently locked at 0 entries (VMX-994)"
    );

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base platform_isolation.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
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

#[test]
fn platform_isolation_ratchet_allows_shrinking_and_rejects_growth() {
    let baseline =
        parse_baseline("crates/a/src/lib.rs|3\ncrates/b/src/host.rs|1\n").expect("valid baseline");

    let shrunk_current = BTreeMap::from([("crates/a/src/lib.rs".to_string(), 2)]);
    assert!(evaluate_source_ratchet(&shrunk_current, &baseline).is_empty());

    let grown_current = BTreeMap::from([
        ("crates/a/src/lib.rs".to_string(), 4),
        ("crates/c/src/new.rs".to_string(), 1),
    ]);
    let violations = evaluate_source_ratchet(&grown_current, &baseline);
    assert_eq!(violations.len(), 2);
    assert!(violations.iter().any(|v| v.contains("crates/a/src/lib.rs")));
    assert!(violations.iter().any(|v| v.contains("crates/c/src/new.rs")));

    let shrunk_baseline = parse_baseline("crates/a/src/lib.rs|2\n").expect("valid baseline");
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline =
        parse_baseline("crates/a/src/lib.rs|4\ncrates/b/src/host.rs|1\ncrates/c/src/new.rs|1\n")
            .expect("valid baseline");
    let growth = evaluate_baseline_growth(&grown_baseline, &baseline);
    assert_eq!(growth.len(), 2);

    assert!(parse_baseline("crates/b/src/lib.rs|1\ncrates/a/src/lib.rs|1\n").is_err());
    assert!(parse_baseline("crates/a/src/lib.rs|1\ncrates/a/src/lib.rs|1\n").is_err());
    assert!(parse_baseline("crates/a/src/lib.rs|0\n").is_err());
    assert!(parse_baseline("crates/a/src/lib.rs\n").is_err());
    assert!(parse_baseline("crates/a/src/platform/macos.rs|1\n").is_err());
    assert!(parse_baseline("crates/a/src/ffi.rs|1\n").is_err());
}

fn collect_workspace_os_cfg_sites(root: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        if is_platform_or_ffi_path(rel_path) {
            return;
        }
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let count = count_desktop_os_cfgs(&file);
        if count > 0 {
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            counts.insert(rel, count);
        }
    });
    counts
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

    fn visit_foreign_item(&mut self, item: &'ast ForeignItem) {
        let attrs = foreign_item_attrs(item);
        if is_test_only_cfg(attrs) {
            return;
        }
        visit::visit_foreign_item(self, item);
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

    fn visit_field(&mut self, field: &'ast Field) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field(self, field);
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        if is_test_only_cfg(&field.attrs) {
            return;
        }
        visit::visit_field_value(self, field);
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        if is_test_only_cfg(&variant.attrs) {
            return;
        }
        visit::visit_variant(self, variant);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if is_test_only_cfg(&arm.attrs) {
            return;
        }
        visit::visit_arm(self, arm);
    }

    fn visit_fn_arg(&mut self, arg: &'ast FnArg) {
        let attrs = match arg {
            FnArg::Receiver(receiver) => receiver.attrs.as_slice(),
            FnArg::Typed(typed) => typed.attrs.as_slice(),
        };
        if is_test_only_cfg(attrs) {
            return;
        }
        visit::visit_fn_arg(self, arg);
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

fn is_platform_or_ffi_path(rel: &Path) -> bool {
    let mut components = rel.components().filter_map(|c| c.as_os_str().to_str());
    while let Some(part) = components.next() {
        if part == "src" {
            return matches!(
                components.next(),
                Some("platform.rs" | "platform" | "ffi.rs" | "ffi")
            );
        }
    }
    false
}

fn evaluate_source_ratchet(
    current: &BTreeMap<String, usize>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (rel, &count) in current {
        let allowed = baseline.get(rel).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{rel}: found {count} inline desktop/host OS cfg site(s), baseline allows {allowed}"
            ));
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
        match base.get(rel).copied() {
            None => violations.push(format!("{rel}: new baseline entry (count {count})")),
            Some(base_count) if count > base_count => violations.push(format!(
                "{rel}: baseline count increased from {base_count} to {count}"
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((path, count_str)) = line.split_once('|') else {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<count>`)",
                index + 1
            ));
        };
        if path.is_empty() || count_str.contains('|') {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<count>`)",
                index + 1
            ));
        }
        if is_platform_or_ffi_path(Path::new(path)) {
            return Err(format!(
                "line {}: exempt platform/ffi path must not appear in baseline: `{path}`",
                index + 1
            ));
        }
        let count: usize = count_str.parse().map_err(|_| {
            format!(
                "line {}: invalid count `{count_str}` in `{line}`",
                index + 1
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{path}`",
                index + 1
            ));
        }
        if let Some(prev) = previous
            && path <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{path}` after `{prev}`)",
                index + 1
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
    if output.status.success() {
        return String::from_utf8(output.stdout).ok();
    }
    None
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

fn foreign_item_attrs(item: &ForeignItem) -> &[Attribute] {
    match item {
        ForeignItem::Fn(node) => &node.attrs,
        ForeignItem::Static(node) => &node.attrs,
        ForeignItem::Type(node) => &node.attrs,
        ForeignItem::Macro(node) => &node.attrs,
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
