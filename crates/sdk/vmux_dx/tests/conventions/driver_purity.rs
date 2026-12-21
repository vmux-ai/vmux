use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use syn::{Attribute, ImplItem, Item, ReturnType, Signature};

use super::Workspace;
use super::file_size::collect_token_lines;

const DRIVER_PURE_HELPER_MIN_LINES: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
struct DriverFileStats {
    lines: usize,
    has_boundary: bool,
    is_module_index: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PureDriverHelper {
    key: String,
    lines: usize,
}

#[test]
fn driver_files_do_not_grow_beyond_merge_base() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let Some(base_files) = load_base_driver_files(&root) else {
        return;
    };
    let mut current_files = BTreeSet::new();
    walk_driver_sources(&crates_dir, &root, &mut |rel_path, _| {
        current_files.insert(rel_path.to_string_lossy().replace('\\', "/"));
    });
    let added = evaluate_driver_file_ratchet(&current_files, &base_files);
    assert!(
        added.is_empty(),
        "do not add new src/driver.rs or src/driver/* files; wrap external handles in thin ECS Resource/Component types mutated by private systems (reserve platform/ or ffi/ strictly for foreign C/ObjC/C++ ABI shims):\n{}",
        added.join("\n")
    );
}

#[test]
fn driver_file_ratchet_rejects_new_driver_files_and_allows_deletions() {
    let base: BTreeSet<String> = [
        "crates/sdk/demo/src/driver.rs".to_string(),
        "crates/sdk/demo/src/driver/io.rs".to_string(),
    ]
    .into_iter()
    .collect();
    let shrunk: BTreeSet<String> = ["crates/sdk/demo/src/driver.rs".to_string()]
        .into_iter()
        .collect();
    assert!(evaluate_driver_file_ratchet(&shrunk, &base).is_empty());
    assert!(evaluate_driver_file_ratchet(&BTreeSet::new(), &base).is_empty());

    let grown: BTreeSet<String> = [
        "crates/sdk/demo/src/driver.rs".to_string(),
        "crates/sdk/demo/src/driver/io.rs".to_string(),
        "crates/sdk/demo/src/driver/new_wrapper.rs".to_string(),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        evaluate_driver_file_ratchet(&grown, &base),
        vec!["crates/sdk/demo/src/driver/new_wrapper.rs".to_string()]
    );

    let replaced: BTreeSet<String> = [
        "crates/sdk/demo/src/driver.rs".to_string(),
        "crates/sdk/demo/src/driver/renamed.rs".to_string(),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        evaluate_driver_file_ratchet(&replaced, &base),
        vec!["crates/sdk/demo/src/driver/renamed.rs".to_string()]
    );

    let revived: BTreeSet<String> = ["crates/sdk/demo/src/driver.rs".to_string()]
        .into_iter()
        .collect();
    assert_eq!(
        evaluate_driver_file_ratchet(&revived, &BTreeSet::new()),
        vec!["crates/sdk/demo/src/driver.rs".to_string()]
    );
}

#[test]
fn driver_files_stay_minimal_and_require_real_external_boundaries() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_driver_sources(&crates_dir, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let current = analyze_driver_file(&file);
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if let Some(error) = evaluate_driver_purity(&rel, &current) {
            violations.push(error);
        }
    });

    assert!(
        violations.is_empty(),
        "src/driver.rs and src/driver/* must contain only minimal OS/FFI/external-runtime I/O boundaries; move pure logic into canonical ECS:\n{}",
        violations.join("\n")
    );
}

#[test]
fn driver_files_do_not_add_pure_stateless_helpers() {
    let root = Workspace::current().0;
    let crates_dir = root.join("crates");
    let mut violations = Vec::new();
    walk_driver_sources(&crates_dir, &root, &mut |rel_path, source| {
        let Ok(file) = syn::parse_file(source) else {
            return;
        };
        let helpers = collect_pure_stateless_helpers(&file);
        if helpers.is_empty() {
            return;
        }
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let base = load_base_pure_helpers(&root, &rel);
        for helper in helpers {
            if let Some(error) = evaluate_pure_helper(&rel, &helper, base.get(&helper.key).copied())
            {
                violations.push(error);
            }
        }
    });

    assert!(
        violations.is_empty(),
        "pure stateless helpers do not belong in src/driver.rs or src/driver/*; keep drivers to minimal external I/O and move pure logic to canonical ECS:\n{}",
        violations.join("\n")
    );
}

#[test]
fn driver_purity_rejects_pure_files_and_accepts_external_boundaries() {
    let pure = syn::parse_file(
        r#"
        pub struct Grid {
            cols: u16,
            rows: u16,
        }
        impl Grid {
            pub fn new(cols: u16, rows: u16) -> Self {
                Self { cols, rows }
            }
        }
        "#,
    )
    .unwrap();
    let pure_stats = analyze_driver_file(&pure);
    assert!(!pure_stats.has_boundary);
    assert!(!pure_stats.is_module_index);
    assert!(evaluate_driver_purity("crates/x/src/driver/grid.rs", &pure_stats).is_some());

    let io_file = syn::parse_file(
        r#"
        use std::fs;
        pub struct Store;
        impl Store {
            pub fn read(path: &std::path::Path) -> std::io::Result<String> {
                fs::read_to_string(path)
            }
        }
        "#,
    )
    .unwrap();
    let io_stats = analyze_driver_file(&io_file);
    assert!(io_stats.has_boundary);
    assert!(evaluate_driver_purity("crates/x/src/driver/store.rs", &io_stats).is_none());

    let index = syn::parse_file(
        r#"
        pub mod io;
        pub mod terminal;
        "#,
    )
    .unwrap();
    let index_stats = analyze_driver_file(&index);
    assert!(index_stats.is_module_index);
    assert!(evaluate_driver_purity("crates/x/src/driver.rs", &index_stats).is_none());
}

#[test]
fn driver_purity_rejects_pure_stateless_helpers_and_ratchets_legacy() {
    let mixed = syn::parse_file(
        r#"
        use std::process::Command;
        pub struct Client;
        impl Client {
            pub fn run() -> std::io::Result<()> {
                Command::new("echo").status()?;
                Ok(())
            }
            fn select_tab(tabs: &[(&str, bool)], wanted: &str) -> Option<usize> {
                for (index, (id, active)) in tabs.iter().enumerate() {
                    if *id == wanted && *active {
                        return Some(index);
                    }
                }
                None
            }
        }
        "#,
    )
    .unwrap();
    let helpers = collect_pure_stateless_helpers(&mixed);
    assert_eq!(helpers.len(), 1);
    assert_eq!(helpers[0].key, "Client::select_tab");
    assert!(evaluate_pure_helper("crates/x/src/driver/client.rs", &helpers[0], None).is_some());
    assert!(
        evaluate_pure_helper(
            "crates/x/src/driver/client.rs",
            &helpers[0],
            Some(helpers[0].lines)
        )
        .is_none()
    );
    assert!(
        evaluate_pure_helper(
            "crates/x/src/driver/client.rs",
            &helpers[0],
            Some(helpers[0].lines - 1)
        )
        .is_some()
    );
}

fn evaluate_driver_purity(rel: &str, current: &DriverFileStats) -> Option<String> {
    if current.is_module_index || current.has_boundary {
        return None;
    }
    Some(format!(
        "{rel}: has {} production token lines in src/driver/ without an external I/O, FFI, or foreign-runtime boundary (move pure logic into canonical ECS components/systems)",
        current.lines
    ))
}

fn evaluate_pure_helper(
    rel: &str,
    helper: &PureDriverHelper,
    base_lines: Option<usize>,
) -> Option<String> {
    if base_lines.is_some_and(|base| helper.lines <= base) {
        return None;
    }
    Some(format!(
        "{rel}: `{}` has {} production token lines without an external I/O/FFI boundary or receiver (move pure logic out of src/driver/)",
        helper.key, helper.lines
    ))
}

fn load_base_pure_helpers(root: &Path, rel: &str) -> BTreeMap<String, usize> {
    let mut candidates = vec![rel.to_string()];
    if let Some(rest) = rel.strip_prefix("crates/sdk/") {
        candidates.push(format!("crates/util/{rest}"));
        candidates.push(format!("crates/feature/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/app/") {
        candidates.push(format!("crates/app/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/feature/") {
        candidates.push(format!("crates/feature/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/") {
        candidates.push(format!("crates/util/{rest}"));
    }
    let source = candidates.into_iter().find_map(|candidate| {
        let output = Command::new("git")
            .args(["show", &format!("origin/main:{candidate}")])
            .current_dir(root)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).ok())
            .flatten()
    });
    let Some(source) = source else {
        return BTreeMap::new();
    };
    let Ok(file) = syn::parse_file(&source) else {
        return BTreeMap::new();
    };
    collect_pure_stateless_helpers(&file)
        .into_iter()
        .map(|helper| (helper.key, helper.lines))
        .collect()
}

fn collect_pure_stateless_helpers(file: &syn::File) -> Vec<PureDriverHelper> {
    let mut helpers = Vec::new();
    for item in &file.items {
        if is_cfg_test_item(item) {
            continue;
        }
        match item {
            Item::Fn(function) => {
                if let Some(helper) = inspect_stateless_helper(
                    &function.sig.ident.to_string(),
                    &function.sig,
                    function,
                ) {
                    helpers.push(helper);
                }
            }
            Item::Impl(block) if block.trait_.is_none() => {
                let owner = block.self_ty.to_token_stream().to_string().replace(' ', "");
                for member in &block.items {
                    let ImplItem::Fn(method) = member else {
                        continue;
                    };
                    if is_cfg_test_attrs(&method.attrs) || method.sig.receiver().is_some() {
                        continue;
                    }
                    let key = format!("{owner}::{}", method.sig.ident);
                    if let Some(helper) = inspect_stateless_helper(&key, &method.sig, method) {
                        helpers.push(helper);
                    }
                }
            }
            _ => {}
        }
    }
    helpers
}

fn inspect_stateless_helper(
    key: &str,
    sig: &Signature,
    tokens: &impl ToTokens,
) -> Option<PureDriverHelper> {
    if returns_self(sig) {
        return None;
    }
    let stream = tokens.to_token_stream();
    let mut lines = BTreeSet::new();
    collect_token_lines(stream.clone(), &mut lines);
    if lines.len() < DRIVER_PURE_HELPER_MIN_LINES {
        return None;
    }
    let text = stream.to_string();
    if text_has_external_boundary(&text) {
        return None;
    }
    Some(PureDriverHelper {
        key: key.to_owned(),
        lines: lines.len(),
    })
}

fn returns_self(sig: &Signature) -> bool {
    let ReturnType::Type(_, ty) = &sig.output else {
        return false;
    };
    let text = ty.to_token_stream().to_string();
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|ident| ident == "Self")
}

fn analyze_driver_file(file: &syn::File) -> DriverFileStats {
    let prod_items: Vec<&Item> = file
        .items
        .iter()
        .filter(|item| !is_cfg_test_item(item))
        .collect();
    let is_module_index = prod_items
        .iter()
        .all(|item| matches!(item, Item::Mod(_) | Item::Use(_)));
    let mut lines = BTreeSet::new();
    let mut has_boundary = false;
    for item in &prod_items {
        let stream = item.to_token_stream();
        collect_token_lines(stream.clone(), &mut lines);
        let text = stream.to_string();
        if text_has_external_boundary(&text) {
            has_boundary = true;
        }
    }
    DriverFileStats {
        lines: lines.len(),
        has_boundary,
        is_module_index,
    }
}

fn text_has_external_boundary(text: &str) -> bool {
    const MARKERS: &[&str] = &[
        "unsafe ",
        "extern \"",
        "std :: fs",
        "std :: io",
        "std :: net",
        "std :: os",
        "std :: process",
        "std :: env",
        "std :: thread",
        "fs ::",
        "io ::",
        "process ::",
        "Command ::",
        "libc ::",
        "objc2",
        "core_foundation",
        "raw_window_handle",
        "tokio",
        "reqwest",
        "hyper",
        "quinn",
        "rusqlite",
        "notify",
        "portable_pty",
        "rfd",
        "arboard",
        "wry",
        "cef",
        "bevy_cef",
        "bevy_tasks",
        "bevy_winit",
        "EventLoopProxy",
        "PageRenderer",
        "ProcessReader",
        "ClipboardHandle",
        "FrameStream",
        "poll_once",
        "McpClient",
        "cargo_packager_updater",
        "muda",
        "MenuEvent",
        "tray_icon",
        "TrayIconBuilder",
        "RecommendedWatcher",
        "RecursiveMode",
        "WebView",
        "webview",
        "VirtualDom",
        "WriteMutations",
        "ab_glyph",
        "nix ::",
        "socket2",
        "polling",
        "serial2",
        "tungstenite",
        "ureq",
        "tempfile",
        "fs_err",
        "tar ::",
        "flate2",
        "xattr",
        "minisign",
        "plist",
        "alacritty_terminal",
        "vte ::",
        "agent_client_protocol",
        "lsp_types",
        "pulldown_cmark",
        "yaml_rust2",
        "syntect",
        "image ::",
        "security_framework",
        "ctrlc",
        "BoundedProcess",
        "ProcessGroup",
        "OwnedProcessGroup",
        "Descriptors",
        "GitEnv",
        "vmux_artifact",
        "vmux_process",
        "vmux_transport",
        "vmux_store",
        "vmux_http",
        "HttpClient",
        "AsyncHttpClient",
        "vmux_quic",
        "Clipboard",
        "vmux_profile",
        "ServicePaths",
        "ProfilePaths",
    ];
    MARKERS.iter().any(|marker| text.contains(marker))
}

fn is_cfg_test_item(item: &Item) -> bool {
    let attrs: &[Attribute] = match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => return false,
    };
    is_cfg_test_attrs(attrs)
}

fn is_cfg_test_attrs(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .to_token_stream()
                .to_string()
                .replace(' ', "")
                .contains("(test)")
    })
}

fn walk_driver_sources(dir: &Path, root: &Path, visit_file: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "tests" | "benches" | "examples" | "lints") {
                continue;
            }
            walk_driver_sources(&path, root, visit_file);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs")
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
        if !is_driver_path(rel) {
            continue;
        }
        if let Ok(source) = std::fs::read_to_string(&path) {
            visit_file(rel, &source);
        }
    }
}

fn evaluate_driver_file_ratchet(
    current: &BTreeSet<String>,
    base: &BTreeSet<String>,
) -> Vec<String> {
    current.difference(base).cloned().collect()
}

fn load_base_driver_files(root: &Path) -> Option<BTreeSet<String>> {
    let base_ref = Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("origin/main"));
    let output = Command::new("git")
        .args(["ls-tree", "-r", "--name-only", &base_ref, "crates/"])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let listing = String::from_utf8(output.stdout).ok()?;
    let mut files = BTreeSet::new();
    for line in listing.lines() {
        let path = Path::new(line);
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("");
        if path.extension().and_then(|v| v.to_str()) != Some("rs")
            || name == "build.rs"
            || name == "tests.rs"
            || name.ends_with("_test.rs")
            || name.ends_with("_tests.rs")
        {
            continue;
        }
        if path.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|n| matches!(n, "target" | "tests" | "benches" | "examples" | "lints"))
        }) {
            continue;
        }
        if is_driver_path(path) {
            files.insert(line.to_string());
        }
    }
    Some(files)
}

fn is_driver_path(rel: &Path) -> bool {
    let stem = rel
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if stem == "driver" {
        return true;
    }
    rel.parent().is_some_and(|parent| {
        parent
            .components()
            .any(|component| component.as_os_str().to_str() == Some("driver"))
    })
}
