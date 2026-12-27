use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::build_sdk_parse::{
    ExtractedApi, build_sdk_feature_map, parse_cargo_deps, parse_cargo_features,
    parse_package_meta, parse_publish_sdk_crates, scan_crate_api,
};

struct RawCrateManifest {
    name: String,
    dir: String,
    in_sdk_closure: bool,
    description: String,
    license: String,
    features: Vec<(String, Vec<String>)>,
    raw_deps: BTreeSet<String>,
    sdk_deps: Vec<String>,
    used_by: Vec<String>,
    sdk_depth: usize,
    has_os_target: bool,
    readme: Option<String>,
    api: ExtractedApi,
    example: Option<(String, String)>,
    sdk_feature: Option<String>,
}

const EXAMPLE_ALIASES: &[(&str, &str)] = &[
    ("channel", "async_channel"),
    ("task", "async_task"),
    ("store", "autosave_store"),
    ("menu", "declarative_menu"),
    ("feature", "external_feature"),
    ("job", "jobs"),
    ("update", "updater"),
];

const OS_ONLY_DEPS: &[&str] = &[
    "axum",
    "bevy_cef",
    "bevy_cef_core",
    "bevy_winit",
    "cargo_metadata",
    "core-foundation",
    "git2",
    "global-hotkey",
    "hyper",
    "keyring",
    "libc",
    "nix",
    "notify",
    "notify-rust",
    "objc2",
    "portable-pty",
    "quinn",
    "reqwest",
    "rfd",
    "rusqlite",
    "sysinfo",
    "tao",
    "tempfile",
    "tokio",
    "tray-icon",
    "which",
    "windows-sys",
    "winit",
    "wry",
];

pub fn generate_sdk_catalog(manifest_dir: &Path, out_dir: &Path) -> Vec<PathBuf> {
    let repo_root = manifest_dir.join("..");
    let vmux_toml_path = repo_root.join("vmux.toml");
    let examples_dir = repo_root.join("examples/primitives");

    println!("cargo:rerun-if-changed={}", vmux_toml_path.display());
    if examples_dir.is_dir() {
        println!("cargo:rerun-if-changed={}", examples_dir.display());
    }

    let vmux_raw = fs::read_to_string(&vmux_toml_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", vmux_toml_path.display()));
    let published = parse_publish_sdk_crates(&vmux_raw);
    let sdk_names: BTreeSet<String> = published.iter().map(|(n, _, _)| n.clone()).collect();

    let sdk_facade_path = repo_root.join("crates/sdk/vmux_sdk/Cargo.toml");
    let sdk_facade_features = fs::read_to_string(&sdk_facade_path)
        .map(|raw| parse_cargo_features(&raw))
        .unwrap_or_default();
    let crate_to_sdk_feature = build_sdk_feature_map(&sdk_facade_features);

    let mut manifests = Vec::with_capacity(published.len());
    let mut example_paths = Vec::new();

    for (name, dir, in_sdk_closure) in published {
        let crate_dir = repo_root.join(&dir);
        let cargo_path = crate_dir.join("Cargo.toml");
        println!("cargo:rerun-if-changed={}", cargo_path.display());
        let cargo_raw = fs::read_to_string(&cargo_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", cargo_path.display()));

        let (description, license) = parse_package_meta(&cargo_raw);
        let features = parse_cargo_features(&cargo_raw);
        let (raw_deps, has_os_target) = parse_cargo_deps(&cargo_raw);
        let sdk_deps: Vec<String> = raw_deps
            .iter()
            .filter(|d| *d != &name && sdk_names.contains(*d))
            .cloned()
            .collect();

        let readme_path = crate_dir.join("README.md");
        let readme = if readme_path.is_file() {
            println!("cargo:rerun-if-changed={}", readme_path.display());
            fs::read_to_string(&readme_path).ok()
        } else {
            None
        };

        let api = scan_crate_api(&crate_dir);
        let example = resolve_primitive_example(&name, &examples_dir, &mut example_paths);
        let sdk_feature = crate_to_sdk_feature.get(&name).cloned();

        manifests.push(RawCrateManifest {
            name,
            dir,
            in_sdk_closure,
            description,
            license,
            features,
            raw_deps,
            sdk_deps,
            used_by: Vec::new(),
            sdk_depth: 0,
            has_os_target,
            readme,
            api,
            example,
            sdk_feature,
        });
    }

    compute_graph_metrics(&mut manifests);
    let generated = emit_rust_catalog(&manifests);
    fs::write(out_dir.join("sdk_catalog_generated.rs"), generated)
        .expect("write sdk_catalog_generated.rs");
    example_paths
}

fn resolve_primitive_example(
    crate_name: &str,
    examples_dir: &Path,
    example_paths: &mut Vec<PathBuf>,
) -> Option<(String, String)> {
    let domain = crate_name.strip_prefix("vmux_").unwrap_or(crate_name);
    let mut candidates = vec![domain];
    for &(alias_domain, file_stem) in EXAMPLE_ALIASES {
        if alias_domain == domain {
            candidates.push(file_stem);
        }
    }
    for stem in candidates {
        let path = examples_dir.join(format!("{stem}.rs"));
        if path.is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
            if let Ok(source) = fs::read_to_string(&path) {
                example_paths.push(path);
                return Some((
                    format!("examples/primitives/{stem}.rs"),
                    source.trim_end().to_string(),
                ));
            }
        }
    }
    None
}

fn compute_graph_metrics(manifests: &mut [RawCrateManifest]) {
    let mut index_by_name = BTreeMap::new();
    for (idx, item) in manifests.iter().enumerate() {
        index_by_name.insert(item.name.clone(), idx);
    }

    let mut rev: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for item in manifests.iter() {
        for dep in &item.sdk_deps {
            rev.entry(dep.clone())
                .or_default()
                .insert(item.name.clone());
        }
    }
    for item in manifests.iter_mut() {
        if let Some(users) = rev.remove(&item.name) {
            item.used_by = users.into_iter().collect();
        }
    }

    let mut memo: BTreeMap<String, usize> = BTreeMap::new();
    for idx in 0..manifests.len() {
        let name = manifests[idx].name.clone();
        let depth = resolve_depth(&name, manifests, &index_by_name, &mut memo, 0);
        manifests[idx].sdk_depth = depth;
    }
}

fn resolve_depth(
    name: &str,
    manifests: &[RawCrateManifest],
    index_by_name: &BTreeMap<String, usize>,
    memo: &mut BTreeMap<String, usize>,
    guard: usize,
) -> usize {
    if let Some(&cached) = memo.get(name) {
        return cached;
    }
    if guard > manifests.len() {
        return 0;
    }
    let Some(&idx) = index_by_name.get(name) else {
        return 0;
    };
    let deps = &manifests[idx].sdk_deps;
    let depth = if deps.is_empty() {
        0
    } else {
        let mut max_dep = 0usize;
        for dep in deps {
            let d = resolve_depth(dep, manifests, index_by_name, memo, guard + 1);
            if d > max_dep {
                max_dep = d;
            }
        }
        max_dep + 1
    };
    memo.insert(name.to_string(), depth);
    depth
}

fn classify_category(name: &str) -> &'static str {
    match name {
        "vmux_sdk" | "vmux_ecs" | "vmux_api" | "vmux_macro" | "vmux_time" | "vmux_task"
        | "vmux_channel" | "vmux_job" | "vmux_query" | "vmux_feature" | "vmux_flag"
        | "vmux_typegen" => "SdkCategory::CoreEcs",
        "vmux_db" | "vmux_store" | "vmux_path" | "vmux_profile" | "vmux_acl" | "vmux_artifact"
        | "vmux_transport" | "vmux_quic" | "vmux_http" | "vmux_project" | "vmux_git"
        | "vmux_worktree" => "SdkCategory::StorageSecurity",
        "vmux_window" | "vmux_page" | "vmux_webview" | "vmux_cef" | "vmux_ui" | "vmux_flex"
        | "vmux_menu" | "vmux_tray" | "vmux_dialog" | "vmux_display" | "vmux_hotkey"
        | "vmux_notify" | "vmux_power" | "vmux_autostart" | "vmux_update" | "vmux_crash"
        | "vmux_capture" | "vmux_i18n" | "vmux_runner" | "vmux_bridge" => {
            "SdkCategory::AppPlatform"
        }
        "vmux_markdown" | "vmux_syntax" | "vmux_diff" | "vmux_lsp" | "vmux_shell"
        | "vmux_process" | "vmux_tui_dom" => "SdkCategory::EditorTerminal",
        "vmux_mcp" | "vmux_tool" | "vmux_vm" => "SdkCategory::AiRuntime",
        "vmux_test" | "vmux_inspect" | "vmux_demo" | "vmux_dx" | "vmux_package" | "vmux_ci" => {
            "SdkCategory::DxTesting"
        }
        _ => "SdkCategory::CoreEcs",
    }
}

fn ui_preview_href(name: &str) -> Option<&'static str> {
    match name {
        "vmux_ui" | "vmux_tui_dom" => Some("/ui"),
        "vmux_git" | "vmux_diff" => Some("/ui#diff-viewer"),
        "vmux_markdown" => Some("/ui#markdown-view"),
        "vmux_menu" => Some("/ui#menu-items"),
        "vmux_dialog" => Some("/ui#dialog"),
        "vmux_notify" => Some("/ui#toast"),
        "vmux_page" => Some("/ui#quickstart"),
        "vmux_window" => Some("/ui/desktop"),
        _ => None,
    }
}

fn compute_capabilities(
    item: &RawCrateManifest,
    all_by_name: &BTreeMap<&str, &RawCrateManifest>,
) -> (bool, bool, bool, bool) {
    let default_feats: &[String] = item
        .features
        .iter()
        .find(|(k, _)| k == "default")
        .map(|(_, v)| v.as_slice())
        .unwrap_or(&[]);
    let default_has_ui = default_feats.iter().any(|f| {
        let lower = f.to_ascii_lowercase();
        lower == "ui"
            || lower == "dioxus"
            || lower == "desktop"
            || lower == "webview"
            || lower == "native"
            || lower.ends_with("/ui")
            || lower.ends_with("/dioxus")
    });
    let headless = !default_has_ui && !matches!(item.name.as_str(), "vmux_cef" | "vmux_webview");
    let has_ui = item
        .features
        .iter()
        .any(|(k, _)| k == "ui" || k == "dioxus")
        || matches!(
            item.name.as_str(),
            "vmux_ui" | "vmux_page" | "vmux_webview" | "vmux_window" | "vmux_cef"
        );
    let has_tui = item.features.iter().any(|(k, _)| k == "tui") || item.name == "vmux_tui_dom";
    let wasm = is_wasm_pure(&item.name, all_by_name, 0);
    (headless, has_ui, has_tui, wasm)
}

fn is_wasm_pure(name: &str, all_by_name: &BTreeMap<&str, &RawCrateManifest>, guard: usize) -> bool {
    if guard > all_by_name.len() {
        return false;
    }
    let Some(item) = all_by_name.get(name) else {
        return true;
    };
    if item.has_os_target {
        return false;
    }
    if matches!(
        name,
        "vmux_cef"
            | "vmux_vm"
            | "vmux_window"
            | "vmux_webview"
            | "vmux_tray"
            | "vmux_hotkey"
            | "vmux_dialog"
            | "vmux_display"
            | "vmux_power"
            | "vmux_autostart"
            | "vmux_crash"
            | "vmux_notify"
            | "vmux_capture"
            | "vmux_process"
            | "vmux_shell"
            | "vmux_db"
            | "vmux_store"
            | "vmux_profile"
            | "vmux_http"
            | "vmux_quic"
            | "vmux_job"
            | "vmux_runner"
            | "vmux_sdk"
            | "vmux_dx"
            | "vmux_package"
            | "vmux_ci"
            | "vmux_demo"
            | "vmux_git"
            | "vmux_worktree"
            | "vmux_mcp"
            | "vmux_lsp"
            | "vmux_tool"
            | "vmux_project"
            | "vmux_artifact"
            | "vmux_bridge"
            | "vmux_update"
            | "vmux_acl"
            | "vmux_test"
    ) {
        return false;
    }
    if item
        .raw_deps
        .iter()
        .any(|d| OS_ONLY_DEPS.contains(&d.as_str()))
    {
        return false;
    }
    for dep in &item.sdk_deps {
        if !is_wasm_pure(dep, all_by_name, guard + 1) {
            return false;
        }
    }
    true
}

fn emit_rust_catalog(manifests: &[RawCrateManifest]) -> String {
    let mut all_by_name = BTreeMap::new();
    for item in manifests {
        all_by_name.insert(item.name.as_str(), item);
    }

    let mut out = String::from("pub const SDK_CRATES: &[SdkCrateEntry] = &[\n");
    for item in manifests {
        let (headless, has_ui, has_tui, wasm) = compute_capabilities(item, &all_by_name);
        let category = classify_category(&item.name);
        let preview = ui_preview_href(&item.name);

        out.push_str("    SdkCrateEntry {\n");
        out.push_str(&format!("        name: {:?},\n", item.name));
        out.push_str(&format!("        dir: {:?},\n", item.dir));
        out.push_str(&format!("        description: {:?},\n", item.description));
        out.push_str(&format!("        license: {:?},\n", item.license));
        out.push_str(&format!("        category: {category},\n"));
        out.push_str(&format!(
            "        in_sdk_closure: {},\n",
            item.in_sdk_closure
        ));
        out.push_str(&format!("        sdk_depth: {},\n", item.sdk_depth));
        out.push_str(&format!("        headless: {headless},\n"));
        out.push_str(&format!("        has_ui: {has_ui},\n"));
        out.push_str(&format!("        has_tui: {has_tui},\n"));
        out.push_str(&format!("        wasm: {wasm},\n"));
        out.push_str(&format!("        sdk_feature: {:?},\n", item.sdk_feature));
        out.push_str(&format!("        ui_preview_href: {preview:?},\n"));
        out.push_str(&format!("        readme: {:?},\n", item.readme));
        out.push_str("        features: &[\n");
        for (fname, fdeps) in &item.features {
            out.push_str(&format!(
                "            SdkFeatureEntry {{ name: {fname:?}, enables: &{fdeps:?} }},\n"
            ));
        }
        out.push_str("        ],\n");
        out.push_str(&format!("        depends_on: &{:?},\n", item.sdk_deps));
        out.push_str(&format!("        used_by: &{:?},\n", item.used_by));
        out.push_str(&format!("        plugins: &{:?},\n", item.api.plugins));
        out.push_str(&format!(
            "        components: &{:?},\n",
            item.api.components
        ));
        out.push_str(&format!("        messages: &{:?},\n", item.api.messages));
        out.push_str(&format!("        events: &{:?},\n", item.api.events));
        out.push_str(&format!("        ui_states: &{:?},\n", item.api.ui_states));
        match &item.example {
            Some((path, src)) => {
                out.push_str(&format!("        example: Some(({path:?}, {src:?})),\n"));
            }
            None => {
                out.push_str("        example: None,\n");
            }
        }
        out.push_str("    },\n");
    }
    out.push_str("];\n");
    out
}
