use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use quote::ToTokens;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Abi, Attribute, Expr, ExprLit, File, ForeignItem, ImplItem, Item, ItemMod, ItemUse, Lit, Macro,
    Meta, Path as SynPath, Stmt, Token, TraitItem, UseTree,
};

use super::support::ast::{
    cfg_requires_test, expr_attrs, foreign_item_attrs, has_test_attr, impl_item_attrs,
    is_platform_path, is_test_only_cfg, item_attrs, stmt_attrs, trait_item_attrs,
};
use super::support::workspace_index;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PlatformPurityKind {
    ForbiddenIo,
    MissingOsMarker,
}

impl PlatformPurityKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::ForbiddenIo => "forbidden_io",
            Self::MissingOsMarker => "missing_os_marker",
        }
    }
}

#[derive(Default)]
struct PlatformFileAnalysis {
    has_os_marker: bool,
    forbidden_io_count: usize,
}

#[test]
fn platform_modules_contain_only_genuine_os_or_ffi_boundaries() {
    let violations: Vec<String> = collect_workspace_platform_purity()
        .into_iter()
        .map(|((rel, kind), count)| {
            format!(
                "{rel} [{}]: found {count} platform purity violation(s)",
                kind.as_str()
            )
        })
        .collect();

    assert!(
        violations.is_empty(),
        "src/platform.rs and src/platform/** are reserved strictly for genuine OS/FFI shims (VMX-987); do not place cross-platform domain/IO services (rusqlite/reqwest/axum/quinn/hyper or pure std::fs) inside src/platform/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn platform_purity_rejects_cross_platform_services_and_accepts_genuine_os_shims() {
    let pure_fs = syn::parse_file(
        r#"
        use std::fs;
        use std::path::Path;

        pub(crate) fn read_all(path: &Path) -> std::io::Result<String> {
            fs::read_to_string(path)
        }
        "#,
    )
    .expect("parse pure fs");
    let pure_fs_analysis = analyze_platform_file(&pure_fs);
    assert!(!pure_fs_analysis.has_os_marker);
    assert_eq!(pure_fs_analysis.forbidden_io_count, 0);

    for (label, source) in [
        (
            "axum",
            "use axum::Router; pub(crate) fn router() -> Router { Router::new() }",
        ),
        (
            "quinn",
            "#[cfg(unix)] use quinn::Endpoint; #[cfg(unix)] pub(crate) fn make() -> Option<Endpoint> { None }",
        ),
        (
            "rusqlite",
            "use rusqlite::Connection; pub(crate) fn open() -> Result<Connection, rusqlite::Error> { Connection::open_in_memory() }",
        ),
        (
            "reqwest",
            "pub(crate) fn client() -> reqwest::Client { reqwest::Client::new() }",
        ),
        (
            "hyper",
            "use hyper::body::Incoming; pub(crate) fn inspect(_body: Incoming) {}",
        ),
    ] {
        let file = syn::parse_file(source).expect("parse forbidden io fixture");
        let analysis = analyze_platform_file(&file);
        assert!(
            analysis.forbidden_io_count > 0,
            "expected forbidden_io detection for {label}"
        );
    }

    for (label, source) in [
        (
            "router",
            r#"#[cfg(target_os = "macos")] mod macos; #[cfg(not(target_os = "macos"))] mod fallback;"#,
        ),
        (
            "libc_ffi",
            "use std::os::unix::io::AsRawFd; pub(crate) fn fd_of(f: &std::fs::File) -> i32 { let _ = libc::O_CLOEXEC; f.as_raw_fd() }",
        ),
        (
            "extern_c",
            r#"unsafe extern "C" { fn custom_native_hook(); }"#,
        ),
        (
            "objc2",
            "use objc2::runtime::AnyObject; pub(crate) fn touch(_obj: *mut AnyObject) {}",
        ),
        (
            "win32_handle",
            "use raw_window_handle::RawWindowHandle; pub(crate) fn inspect(handle: RawWindowHandle) -> bool { matches!(handle, RawWindowHandle::Win32(_)) }",
        ),
    ] {
        let file = syn::parse_file(source).expect("parse valid platform fixture");
        let analysis = analyze_platform_file(&file);
        assert!(
            analysis.has_os_marker,
            "expected valid OS/FFI marker detection for {label}"
        );
        assert_eq!(analysis.forbidden_io_count, 0);
    }

    for (path, expected) in [
        ("crates/a/src/platform/macos.rs", true),
        ("crates/a/src/platform/linux.rs", true),
        ("crates/a/src/platform/windows.rs", true),
        ("crates/a/src/platform/unix.rs", true),
        ("crates/a/src/platform/posix.rs", true),
        ("crates/a/src/platform/ios.rs", true),
        ("crates/a/src/platform/android.rs", true),
        ("crates/a/src/platform/fallback.rs", true),
        ("crates/a/src/platform/other.rs", true),
        ("crates/a/src/platform/clipboard/linux.rs", true),
        ("crates/a/src/platform/macos/embedder.rs", true),
        ("crates/a/src/platform/macos/nested/deep.rs", true),
        ("crates/a/src/platform/unix/bounded.rs", true),
        ("crates/a/src/platform/windows/hook.rs", true),
        ("crates/a/src/platform/ios/capture.rs", true),
        ("crates/a/src/platform/android/bridge.rs", true),
        ("crates/a/src/platform.rs", false),
        ("crates/a/src/platform/fs.rs", false),
        ("crates/a/src/platform/foo.rs", false),
        ("crates/a/src/platform/explorer.rs", false),
        ("crates/a/src/platform/foo/bar.rs", false),
    ] {
        assert_eq!(is_os_target_path(Path::new(path)), expected, "{path}");
    }
}

#[test]
fn platform_purity_propagates_os_gating_to_nested_os_modules() {
    let entries = [
        (
            "crates/a/src/platform.rs",
            r#"#[cfg(target_os = "macos")] mod macos; #[cfg(target_os = "linux")] mod custom_linux; mod foo;"#,
        ),
        (
            "crates/a/src/platform/macos/embedder.rs",
            "pub(crate) struct Embedder;",
        ),
        (
            "crates/a/src/platform/custom_linux/helper.rs",
            "pub(crate) struct Helper;",
        ),
        (
            "crates/a/src/platform/unix/worker.rs",
            "pub(crate) struct Worker;",
        ),
        (
            "crates/a/src/platform/foo.rs",
            "pub(crate) struct CrossPlatform;",
        ),
        (
            "crates/a/src/platform/macos/bad_io.rs",
            "pub(crate) fn client() -> reqwest::Client { reqwest::Client::new() }",
        ),
    ];
    let parsed: Vec<(String, File)> = entries
        .into_iter()
        .map(|(path, src)| (path.to_string(), syn::parse_file(src).expect(path)))
        .collect();
    let files: BTreeMap<&str, &File> = parsed
        .iter()
        .map(|(path, file)| (path.as_str(), file))
        .collect();

    let counts = collect_platform_purity_from_files(&files);
    assert_eq!(
        counts,
        BTreeMap::from([
            (
                (
                    "crates/a/src/platform/foo.rs".to_string(),
                    PlatformPurityKind::MissingOsMarker,
                ),
                1,
            ),
            (
                (
                    "crates/a/src/platform/macos/bad_io.rs".to_string(),
                    PlatformPurityKind::ForbiddenIo,
                ),
                2,
            ),
        ])
    );
}

fn collect_workspace_platform_purity() -> BTreeMap<(String, PlatformPurityKind), usize> {
    workspace_index().with_parsed_files(|workspace| {
        let mut parsed_files: BTreeMap<&str, &File> = BTreeMap::new();
        for (meta, file) in workspace.production_files() {
            if is_platform_path(Path::new(&meta.rel_path)) {
                parsed_files.insert(&meta.rel_path, file);
            }
        }
        collect_platform_purity_from_files(&parsed_files)
    })
}

fn collect_platform_purity_from_files(
    parsed_files: &BTreeMap<&str, &File>,
) -> BTreeMap<(String, PlatformPurityKind), usize> {
    let os_gated_stubs = collect_os_gated_stub_paths(parsed_files);
    let mut counts = BTreeMap::new();
    for (&rel, &file) in parsed_files {
        let analysis = analyze_platform_file(file);
        if analysis.forbidden_io_count > 0 {
            counts.insert(
                (rel.to_string(), PlatformPurityKind::ForbiddenIo),
                analysis.forbidden_io_count,
            );
        }
        if !analysis.has_os_marker
            && !os_gated_stubs.contains(rel)
            && !is_os_target_path(Path::new(rel))
        {
            counts.insert((rel.to_string(), PlatformPurityKind::MissingOsMarker), 1);
        }
    }
    counts
}

fn is_os_target_path(rel: &Path) -> bool {
    let mut components = rel.components().filter_map(|c| c.as_os_str().to_str());
    let mut in_platform_dir = false;
    while let Some(part) = components.next() {
        if part == "src" {
            in_platform_dir = components.next() == Some("platform");
            break;
        }
    }
    if !in_platform_dir {
        return false;
    }
    components.any(|segment| {
        let stem = segment.strip_suffix(".rs").unwrap_or(segment);
        matches!(
            stem,
            "macos"
                | "linux"
                | "windows"
                | "unix"
                | "posix"
                | "ios"
                | "android"
                | "fallback"
                | "other"
        )
    })
}

fn collect_os_gated_stub_paths(files: &BTreeMap<&str, &File>) -> BTreeSet<String> {
    let mut gated_prefixes = Vec::new();
    for (&rel, &file) in files {
        let Some(parent_dir) = rel.strip_suffix(".rs") else {
            continue;
        };
        for item in &file.items {
            let Item::Mod(module) = item else {
                continue;
            };
            if module.content.is_some() {
                continue;
            }
            if attrs_reference_os_cfg(&module.attrs) {
                gated_prefixes.push(format!("{parent_dir}/{}", module.ident));
            }
        }
    }

    let mut stubs = BTreeSet::new();
    for &rel in files.keys() {
        for prefix in &gated_prefixes {
            if rel == format!("{prefix}.rs") || rel.starts_with(&format!("{prefix}/")) {
                stubs.insert(rel.to_string());
            }
        }
    }
    stubs
}

fn analyze_platform_file(file: &File) -> PlatformFileAnalysis {
    let mut visitor = PlatformPurityVisitor::default();
    visitor.visit_file(file);
    PlatformFileAnalysis {
        has_os_marker: visitor.has_os_marker,
        forbidden_io_count: visitor.forbidden_io_count,
    }
}

#[derive(Default)]
struct PlatformPurityVisitor {
    has_os_marker: bool,
    forbidden_io_count: usize,
}

impl PlatformPurityVisitor {
    fn inspect_use_tree(&mut self, tree: &UseTree, root_ident: Option<&str>) {
        match tree {
            UseTree::Path(path) => {
                let ident = path.ident.to_string();
                let root = root_ident.unwrap_or(ident.as_str());
                if root_ident.is_none() && is_forbidden_io_crate(&ident) {
                    self.forbidden_io_count += 1;
                }
                if is_os_marker_ident(&ident) || (root == "std" && ident == "os") {
                    self.has_os_marker = true;
                }
                self.inspect_use_tree(&path.tree, Some(root));
            }
            UseTree::Name(name) => {
                let ident = name.ident.to_string();
                if root_ident.is_none() && is_forbidden_io_crate(&ident) {
                    self.forbidden_io_count += 1;
                }
                if is_os_marker_ident(&ident) {
                    self.has_os_marker = true;
                }
            }
            UseTree::Rename(rename) => {
                let ident = rename.ident.to_string();
                if root_ident.is_none() && is_forbidden_io_crate(&ident) {
                    self.forbidden_io_count += 1;
                }
                if is_os_marker_ident(&ident) {
                    self.has_os_marker = true;
                }
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.inspect_use_tree(item, root_ident);
                }
            }
            UseTree::Glob(_) => {}
        }
    }
}

impl<'ast> Visit<'ast> for PlatformPurityVisitor {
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

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if is_test_only_cfg(&module.attrs) || has_test_attr(&module.attrs) {
            return;
        }
        if matches!(
            module.ident.to_string().as_str(),
            "macos" | "linux" | "windows" | "unix" | "ios" | "android" | "fallback" | "other"
        ) {
            self.has_os_marker = true;
        }
        visit::visit_item_mod(self, module);
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        if is_test_only_cfg(&item.attrs) || has_test_attr(&item.attrs) {
            return;
        }
        for attr in &item.attrs {
            self.visit_attribute(attr);
        }
        self.inspect_use_tree(&item.tree, None);
    }

    fn visit_abi(&mut self, abi: &'ast Abi) {
        if abi
            .name
            .as_ref()
            .is_some_and(|lit| matches!(lit.value().as_str(), "C" | "C-unwind" | "system"))
        {
            self.has_os_marker = true;
        }
        visit::visit_abi(self, abi);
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
        if is_test_only_cfg(foreign_item_attrs(item)) {
            return;
        }
        self.has_os_marker = true;
        visit::visit_foreign_item(self, item);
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

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        if attr_meta_references_os(&attr.meta) {
            self.has_os_marker = true;
        }
    }

    fn visit_path(&mut self, path: &'ast SynPath) {
        let segments: Vec<String> = path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        if segments.len() >= 2 && is_forbidden_io_crate(&segments[0]) {
            self.forbidden_io_count += 1;
        }
        if segments.len() >= 2 && segments[0] == "std" && segments[1] == "os" {
            self.has_os_marker = true;
        }
        if segments.len() >= 2 && segments[0] == "windows" {
            self.has_os_marker = true;
        }
        for seg in &segments {
            if is_os_marker_ident(seg) {
                self.has_os_marker = true;
            }
        }
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let text = mac.to_token_stream().to_string();
        if text.contains("objc2")
            || text.contains("libc")
            || text.contains("target_os")
            || text.contains("cfg ! (unix")
            || text.contains("cfg ! (windows")
        {
            self.has_os_marker = true;
        }
    }
}

fn is_forbidden_io_crate(ident: &str) -> bool {
    matches!(ident, "rusqlite" | "reqwest" | "axum" | "quinn" | "hyper")
}

fn is_os_marker_ident(ident: &str) -> bool {
    matches!(
        ident,
        "objc2"
            | "libc"
            | "windows_sys"
            | "core_foundation"
            | "core_graphics"
            | "security_framework"
            | "nix"
            | "RawFd"
            | "RawHandle"
            | "AsRawFd"
            | "RawWindowHandle"
            | "wry"
            | "gtk"
            | "webkit"
            | "cocoa"
            | "mach2"
    ) || ident.starts_with("apple_")
        || ident.starts_with("objc2_")
}

fn attrs_reference_os_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr_meta_references_os(&attr.meta))
}

fn attr_meta_references_os(meta: &Meta) -> bool {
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
        return items.iter().any(meta_references_os);
    }
    if list.path.is_ident("cfg_attr") {
        let Some(condition) = items.first() else {
            return false;
        };
        if cfg_requires_test(condition) {
            return false;
        }
        return meta_references_os(condition) || items.iter().skip(1).any(attr_meta_references_os);
    }
    false
}

fn meta_references_os(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("unix") || path.is_ident("windows"),
        Meta::NameValue(nv) => {
            let Expr::Lit(ExprLit {
                lit: Lit::Str(_), ..
            }) = &nv.value
            else {
                return false;
            };
            nv.path.is_ident("target_os") || nv.path.is_ident("target_family")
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
            items.iter().any(meta_references_os)
        }
    }
}
