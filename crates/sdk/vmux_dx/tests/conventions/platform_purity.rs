use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use quote::ToTokens;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Abi, Attribute, Expr, ExprLit, File, ForeignItem, ImplItem, Item, ItemMod, Lit, Meta,
    Path as SynPath, Stmt, Token, TraitItem, UseTree,
};

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/platform_purity.baseline";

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

    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "forbidden_io" => Ok(Self::ForbiddenIo),
            "missing_os_marker" => Ok(Self::MissingOsMarker),
            _ => Err(format!(
                "unknown platform purity kind `{raw}` (expected `forbidden_io` or `missing_os_marker`)"
            )),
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
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let baseline_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_baseline(&baseline_text).expect("valid platform_purity.baseline");
    let current = collect_workspace_platform_purity(&root);
    let violations = evaluate_source_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "src/platform.rs and src/platform/** are reserved strictly for genuine OS/FFI shims (VMX-987); do not place cross-platform domain/IO services (rusqlite/reqwest/axum/quinn/hyper or pure std::fs) inside src/platform/:\n{}",
        violations.join("\n")
    );
}

#[test]
fn platform_purity_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(BASELINE_REL_PATH);
    let current_text = fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current = parse_baseline(&current_text).expect("valid platform_purity.baseline");
    assert!(current.is_empty());

    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base platform_purity.baseline");
        let added = evaluate_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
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
}

#[test]
fn platform_purity_ratchet_allows_shrinking_and_rejects_growth() {
    let baseline = parse_baseline(
        "crates/a/src/platform.rs|forbidden_io|2\ncrates/a/src/platform.rs|missing_os_marker|1\ncrates/b/src/platform/fs.rs|missing_os_marker|1\n",
    )
    .expect("valid baseline");

    let shrunk = BTreeMap::from([(
        (
            "crates/a/src/platform.rs".to_string(),
            PlatformPurityKind::ForbiddenIo,
        ),
        1,
    )]);
    assert!(evaluate_source_ratchet(&shrunk, &baseline).is_empty());

    let grown = BTreeMap::from([
        (
            (
                "crates/a/src/platform.rs".to_string(),
                PlatformPurityKind::ForbiddenIo,
            ),
            3,
        ),
        (
            (
                "crates/c/src/platform/db.rs".to_string(),
                PlatformPurityKind::MissingOsMarker,
            ),
            1,
        ),
    ]);
    let violations = evaluate_source_ratchet(&grown, &baseline);
    assert_eq!(violations.len(), 2);

    let shrunk_baseline =
        parse_baseline("crates/a/src/platform.rs|forbidden_io|1\n").expect("valid shrunk");
    assert!(evaluate_baseline_growth(&shrunk_baseline, &baseline).is_empty());

    let grown_baseline = parse_baseline(
        "crates/a/src/platform.rs|forbidden_io|3\ncrates/a/src/platform.rs|missing_os_marker|1\ncrates/b/src/platform/fs.rs|missing_os_marker|1\ncrates/c/src/platform/db.rs|forbidden_io|1\n",
    )
    .expect("valid grown");
    assert_eq!(
        evaluate_baseline_growth(&grown_baseline, &baseline).len(),
        2
    );

    assert!(
        parse_baseline(
            "crates/b/src/platform.rs|forbidden_io|1\ncrates/a/src/platform.rs|forbidden_io|1\n"
        )
        .is_err()
    );
    assert!(parse_baseline("crates/a/src/platform.rs|forbidden_io|0\n").is_err());
    assert!(parse_baseline("crates/a/src/platform.rs|other|1\n").is_err());
    assert!(parse_baseline("crates/a/src/lib.rs|missing_os_marker|1\n").is_err());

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
    let files: BTreeMap<String, File> = entries
        .into_iter()
        .map(|(path, src)| (path.to_string(), syn::parse_file(src).expect(path)))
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

fn collect_workspace_platform_purity(root: &Path) -> BTreeMap<(String, PlatformPurityKind), usize> {
    let mut parsed_files: BTreeMap<String, File> = BTreeMap::new();
    walk_production_sources(&root.join("crates"), root, &mut |rel_path, source| {
        if !is_platform_path(rel_path) {
            return;
        }
        if let Ok(file) = syn::parse_file(source) {
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            parsed_files.insert(rel, file);
        }
    });

    collect_platform_purity_from_files(&parsed_files)
}

fn collect_platform_purity_from_files(
    parsed_files: &BTreeMap<String, File>,
) -> BTreeMap<(String, PlatformPurityKind), usize> {
    let os_gated_stubs = collect_os_gated_stub_paths(parsed_files);
    let mut counts = BTreeMap::new();
    for (rel, file) in parsed_files {
        let analysis = analyze_platform_file(file);
        if analysis.forbidden_io_count > 0 {
            counts.insert(
                (rel.clone(), PlatformPurityKind::ForbiddenIo),
                analysis.forbidden_io_count,
            );
        }
        if !analysis.has_os_marker
            && !os_gated_stubs.contains(rel)
            && !is_os_target_path(Path::new(rel))
        {
            counts.insert((rel.clone(), PlatformPurityKind::MissingOsMarker), 1);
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

fn collect_os_gated_stub_paths(files: &BTreeMap<String, File>) -> BTreeSet<String> {
    let mut gated_prefixes = Vec::new();
    for (rel, file) in files {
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
    for rel in files.keys() {
        for prefix in &gated_prefixes {
            if rel == &format!("{prefix}.rs") || rel.starts_with(&format!("{prefix}/")) {
                stubs.insert(rel.clone());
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
                if is_os_marker_ident(&ident) {
                    self.has_os_marker = true;
                }
                if root == "std" && ident == "os" {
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

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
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
        if is_test_only_cfg(foreign_item_attrs(item)) {
            return;
        }
        self.has_os_marker = true;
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

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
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

fn is_platform_path(rel: &Path) -> bool {
    let mut components = rel.components().filter_map(|c| c.as_os_str().to_str());
    while let Some(part) = components.next() {
        if part == "src" {
            return matches!(components.next(), Some("platform.rs" | "platform"));
        }
    }
    false
}

fn evaluate_source_ratchet(
    current: &BTreeMap<(String, PlatformPurityKind), usize>,
    baseline: &BTreeMap<(String, PlatformPurityKind), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        let allowed = baseline.get(key).copied().unwrap_or(0);
        if count > allowed {
            violations.push(format!(
                "{} [{}]: found {count} platform purity violation(s), baseline allows {allowed}",
                key.0,
                key.1.as_str()
            ));
        }
    }
    violations
}

fn evaluate_baseline_growth(
    current: &BTreeMap<(String, PlatformPurityKind), usize>,
    base: &BTreeMap<(String, PlatformPurityKind), usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (key, &count) in current {
        match base.get(key).copied() {
            None => violations.push(format!(
                "{} [{}]: new baseline entry (count {count})",
                key.0,
                key.1.as_str()
            )),
            Some(base_count) if count > base_count => violations.push(format!(
                "{} [{}]: baseline count increased from {base_count} to {count}",
                key.0,
                key.1.as_str()
            )),
            Some(_) => {}
        }
    }
    violations
}

fn parse_baseline(content: &str) -> Result<BTreeMap<(String, PlatformPurityKind), usize>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<path>|<kind>|<count>`)",
                index + 1
            ));
        }
        let path = parts[0];
        if !is_platform_path(Path::new(path)) {
            return Err(format!(
                "line {}: non-platform path must not appear in platform_purity.baseline: `{path}`",
                index + 1
            ));
        }
        let kind = PlatformPurityKind::parse(parts[1])
            .map_err(|error| format!("line {}: {error} in `{line}`", index + 1))?;
        let count: usize = parts[2].parse().map_err(|_| {
            format!(
                "line {}: invalid count `{}` in `{line}`",
                index + 1,
                parts[2]
            )
        })?;
        if count == 0 {
            return Err(format!(
                "line {}: baseline count must be > 0 for `{path}|{}`",
                index + 1,
                kind.as_str()
            ));
        }
        if let Some(prev) = previous
            && line <= prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{line}` after `{prev}`)",
                index + 1
            ));
        }
        previous = Some(line);
        let key = (path.to_string(), kind);
        if entries.insert(key, count).is_some() {
            return Err(format!(
                "line {}: duplicate baseline key `{path}|{}`",
                index + 1,
                kind.as_str()
            ));
        }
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
