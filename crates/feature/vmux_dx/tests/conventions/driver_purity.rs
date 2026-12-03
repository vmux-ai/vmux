use quote::ToTokens;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use syn::{Attribute, Item};

use super::Workspace;
use super::file_size::collect_token_lines;

#[derive(Clone, Debug, PartialEq, Eq)]
struct DriverFileStats {
    lines: usize,
    fingerprint: String,
    has_boundary: bool,
    is_module_index: bool,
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
        if current.is_module_index || current.has_boundary {
            return;
        }
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        let base = load_base_source(&root, &rel)
            .and_then(|text| syn::parse_file(&text).ok())
            .map(|parsed| analyze_driver_file(&parsed));
        if let Some(error) = evaluate_driver_purity(&rel, &current, base.as_ref()) {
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
fn driver_purity_rejects_new_pure_files_accepts_io_and_ratchets_legacy() {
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
    assert!(evaluate_driver_purity("crates/x/src/driver/grid.rs", &pure_stats, None).is_some());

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
    assert!(evaluate_driver_purity("crates/x/src/driver/store.rs", &io_stats, None).is_none());

    let index = syn::parse_file(
        r#"
        pub mod io;
        pub mod terminal;
        "#,
    )
    .unwrap();
    let index_stats = analyze_driver_file(&index);
    assert!(index_stats.is_module_index);

    let same = pure_stats.clone();
    assert!(
        evaluate_driver_purity("crates/x/src/driver/grid.rs", &pure_stats, Some(&same)).is_none()
    );

    let larger = DriverFileStats {
        lines: pure_stats.lines + 5,
        fingerprint: "legacy-larger".into(),
        has_boundary: false,
        is_module_index: false,
    };
    assert!(
        evaluate_driver_purity("crates/x/src/driver/grid.rs", &pure_stats, Some(&larger)).is_none()
    );

    let smaller = DriverFileStats {
        lines: pure_stats.lines.saturating_sub(2),
        fingerprint: "legacy-smaller".into(),
        has_boundary: false,
        is_module_index: false,
    };
    assert!(
        evaluate_driver_purity("crates/x/src/driver/grid.rs", &pure_stats, Some(&smaller))
            .is_some()
    );
}

fn evaluate_driver_purity(
    rel: &str,
    current: &DriverFileStats,
    base: Option<&DriverFileStats>,
) -> Option<String> {
    if current.is_module_index || current.has_boundary {
        return None;
    }
    if let Some(prev) = base
        && !prev.is_module_index
        && !prev.has_boundary
        && (current.fingerprint == prev.fingerprint || current.lines < prev.lines)
    {
        return None;
    }
    Some(format!(
        "{rel}: has {} production token lines in src/driver/ without an external I/O, FFI, or foreign-runtime boundary (move pure logic into canonical ECS components/systems)",
        current.lines
    ))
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
    let mut normalized = String::new();
    let mut has_boundary = false;
    for item in &prod_items {
        let stream = item.to_token_stream();
        collect_token_lines(stream.clone(), &mut lines);
        let text = stream.to_string();
        if text_has_external_boundary(&text) {
            has_boundary = true;
        }
        normalized.push_str(&text);
        normalized.push('\n');
    }
    let fingerprint = format!("{:x}", Sha256::digest(normalized.as_bytes()));
    DriverFileStats {
        lines: lines.len(),
        fingerprint,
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
        "syntect",
        "image ::",
        "security_framework",
        "ctrlc",
        "vmux_spawn",
        "vmux_process",
        "vmux_transport",
        "vmux_watch",
        "vmux_store",
        "vmux_http",
        "vmux_quic",
        "vmux_clipboard",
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

fn load_base_source(root: &Path, rel: &str) -> Option<String> {
    let mut candidates = vec![rel.to_string()];
    if let Some(rest) = rel.strip_prefix("crates/sdk/") {
        candidates.push(format!("crates/util/{rest}"));
        candidates.push(format!("crates/feature/{rest}"));
    } else if let Some(rest) = rel.strip_prefix("crates/product/") {
        candidates.push(format!("crates/util/{rest}"));
    }
    for candidate in candidates {
        let output = Command::new("git")
            .args(["show", &format!("origin/main:{candidate}")])
            .current_dir(root)
            .output()
            .ok()?;
        if output.status.success() {
            return String::from_utf8(output.stdout).ok();
        }
    }
    None
}
