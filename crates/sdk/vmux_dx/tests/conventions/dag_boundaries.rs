use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use super::Workspace;

const BASELINE_REL_PATH: &str = "crates/sdk/vmux_dx/tests/conventions/dag_boundaries.baseline";
const MAX_SDK_DEPTH: usize = 4;
const SDK_FACADE_CRATE: &str = "vmux_sdk";
const FORBIDDEN_WINDOW_DEPS: &[&str] = &["vmux_page", "vmux_ui"];
const FORBIDDEN_CEF_DEPS: &[&str] = &["async-channel", "bevy", "objc"];
const EXACT_ENTRY_PREFIXES: &[&str] = &[
    "cef_legacy|",
    "cef_product_dep|",
    "feature_browser_dep|",
    "product_infra_dep|",
    "user_app_location|",
    "user_app_name|",
    "window_dep|",
];

#[derive(Debug, Default, PartialEq, Eq)]
struct DagBaseline {
    sdk_depths: BTreeMap<String, usize>,
    entries: BTreeSet<String>,
}

#[test]
fn sdk_max_depth_within_budget() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH));
    let graph = collect_sdk_dependency_graph(&root);
    let mut violations = check_no_sdk_crate_depends_on_facade(&graph);

    match compute_sdk_depths(&graph) {
        Ok(depths) => {
            violations.extend(evaluate_sdk_depth_ratchet(
                &depths,
                &graph,
                &baseline.sdk_depths,
            ));
        }
        Err(cycle_error) => violations.push(cycle_error),
    }

    assert!(
        violations.is_empty(),
        "SDK Cargo DAG depth budget (<= {MAX_SDK_DEPTH}) violations or stale entries in {BASELINE_REL_PATH}:\n{}",
        violations.join("\n")
    );
}

#[test]
fn window_has_no_ui_or_page_dep() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH));
    let manifest_path = root.join("crates/sdk/vmux_window/Cargo.toml");
    let content = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", manifest_path.display()));
    let actual = collect_window_forbidden_deps(&content);
    let allowed = baseline_entries_with_prefixes(&baseline.entries, &["window_dep|"]);
    let violations = evaluate_exact_ratchet(&actual, &allowed, "vmux_window forbidden dep");

    assert!(
        violations.is_empty(),
        "crates/sdk/vmux_window must not depend on vmux_page or vmux_ui (or retain stale entries in {BASELINE_REL_PATH}):\n{}",
        violations.join("\n")
    );
}

#[test]
fn cef_isolation_and_patch_retirement() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH));
    let actual = collect_cef_isolation_findings(&root);
    let allowed =
        baseline_entries_with_prefixes(&baseline.entries, &["cef_legacy|", "cef_product_dep|"]);
    let violations = evaluate_exact_ratchet(&actual, &allowed, "CEF isolation");

    assert!(
        violations.is_empty(),
        "CEF isolation / patches/bevy_cef retirement violations or stale entries in {BASELINE_REL_PATH}:\n{}",
        violations.join("\n")
    );
}

#[test]
fn no_product_infra_to_feature_edges() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH));
    let actual = collect_product_infra_feature_edges(&root);
    let allowed = baseline_entries_with_prefixes(
        &baseline.entries,
        &["product_infra_dep|", "feature_browser_dep|"],
    );
    let violations = evaluate_exact_ratchet(&actual, &allowed, "product infra/feature edge");

    assert!(
        violations.is_empty(),
        "product infra -> feature and feature -> vmux_browser edges are forbidden (or stale in {BASELINE_REL_PATH}):\n{}",
        violations.join("\n")
    );
}

#[test]
fn user_apps_live_under_product_app_with_two_word_names() {
    let root = Workspace::current().0;
    let baseline = read_baseline(&root.join(BASELINE_REL_PATH));
    let actual = collect_user_app_layout_findings(&root);
    let allowed = baseline_entries_with_prefixes(
        &baseline.entries,
        &["user_app_location|", "user_app_name|"],
    );
    let violations = evaluate_exact_ratchet(&actual, &allowed, "user app layout");

    assert!(
        violations.is_empty(),
        "user-started app crates must live under crates/product/app/* with 2-word vmux_<name> names (or retire stale entries in {BASELINE_REL_PATH}):\n{}",
        violations.join("\n")
    );
}

#[test]
fn dag_boundaries_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let current = read_baseline(&root.join(BASELINE_REL_PATH));
    if let Some(base_text) = load_base_file(&root, BASELINE_REL_PATH) {
        let base = parse_baseline(&base_text).expect("valid base dag_boundaries.baseline");
        let growth = evaluate_baseline_growth(&current, &base);
        assert!(
            growth.is_empty(),
            "do not add or increase entries in {BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            growth.join("\n")
        );
    }
}

#[test]
fn dag_boundaries_depth_and_ratchet_catch_regressions_cycles_and_stale_entries() {
    let graph = BTreeMap::from([
        ("vmux_a".to_string(), BTreeSet::new()),
        ("vmux_b".to_string(), BTreeSet::from(["vmux_a".to_string()])),
        ("vmux_c".to_string(), BTreeSet::from(["vmux_b".to_string()])),
        ("vmux_d".to_string(), BTreeSet::from(["vmux_c".to_string()])),
        ("vmux_e".to_string(), BTreeSet::from(["vmux_d".to_string()])),
        ("vmux_f".to_string(), BTreeSet::from(["vmux_e".to_string()])),
        ("vmux_g".to_string(), BTreeSet::from(["vmux_f".to_string()])),
    ]);
    let depths = compute_sdk_depths(&graph).expect("acyclic graph");
    assert_eq!(depths.get("vmux_a"), Some(&0));
    assert_eq!(depths.get("vmux_e"), Some(&4));
    assert_eq!(depths.get("vmux_f"), Some(&5));
    assert_eq!(depths.get("vmux_g"), Some(&6));

    let exact_baseline = BTreeMap::from([("vmux_f".to_string(), 5), ("vmux_g".to_string(), 6)]);
    assert!(evaluate_sdk_depth_ratchet(&depths, &graph, &exact_baseline).is_empty());

    let regressed_baseline = BTreeMap::from([("vmux_f".to_string(), 5), ("vmux_g".to_string(), 5)]);
    let regressed = evaluate_sdk_depth_ratchet(&depths, &graph, &regressed_baseline);
    assert_eq!(regressed.len(), 1);
    assert!(regressed[0].contains("vmux_g"), "{regressed:?}");
    assert!(
        regressed[0].contains("regressed from 5 to 6"),
        "{regressed:?}"
    );

    let missing_baseline = BTreeMap::from([("vmux_f".to_string(), 5)]);
    let missing = evaluate_sdk_depth_ratchet(&depths, &graph, &missing_baseline);
    assert_eq!(missing.len(), 1);
    assert!(missing[0].contains("vmux_g"), "{missing:?}");

    let stale_baseline = BTreeMap::from([
        ("vmux_e".to_string(), 5),
        ("vmux_f".to_string(), 6),
        ("vmux_g".to_string(), 6),
    ]);
    let stale = evaluate_sdk_depth_ratchet(&depths, &graph, &stale_baseline);
    assert_eq!(stale.len(), 2, "{stale:?}");
    assert!(stale.iter().any(|item| item.contains("sdk_depth|vmux_e|5")));
    assert!(stale.iter().any(|item| item.contains("sdk_depth|vmux_f|6")));

    let cyclic = BTreeMap::from([
        ("vmux_x".to_string(), BTreeSet::from(["vmux_y".to_string()])),
        ("vmux_y".to_string(), BTreeSet::from(["vmux_x".to_string()])),
    ]);
    assert!(compute_sdk_depths(&cyclic).is_err());

    let facade_bad = BTreeMap::from([
        (
            "vmux_bad".to_string(),
            BTreeSet::from([SDK_FACADE_CRATE.to_string()]),
        ),
        (SDK_FACADE_CRATE.to_string(), BTreeSet::new()),
    ]);
    assert_eq!(check_no_sdk_crate_depends_on_facade(&facade_bad).len(), 1);
}

#[test]
fn dag_boundaries_exact_ratchet_and_baseline_parser_reject_growth_and_stale_entries() {
    let base = parse_baseline(
        "cef_legacy|workspace_dep:bevy_cef\nsdk_depth|vmux_mcp|8\nwindow_dep|vmux_page\n",
    )
    .expect("valid baseline");

    let shrunk = parse_baseline("sdk_depth|vmux_mcp|6\n").expect("valid shrunk baseline");
    assert!(evaluate_baseline_growth(&shrunk, &base).is_empty());

    let grown = parse_baseline(
        "cef_legacy|workspace_dep:bevy_cef\nsdk_depth|vmux_mcp|9\nwindow_dep|vmux_page\nwindow_dep|vmux_ui\n",
    )
    .expect("valid grown baseline");
    let growth = evaluate_baseline_growth(&grown, &base);
    assert_eq!(growth.len(), 2, "{growth:?}");
    assert!(growth.iter().any(|item| item.contains("vmux_mcp")));
    assert!(
        growth
            .iter()
            .any(|item| item.contains("window_dep|vmux_ui"))
    );

    assert!(parse_baseline("window_dep|vmux_ui\nwindow_dep|vmux_page\n").is_err());
    assert!(parse_baseline("window_dep|vmux_ui\nwindow_dep|vmux_ui\n").is_err());
    assert!(parse_baseline("sdk_depth|vmux_a|4\n").is_err());
    assert!(parse_baseline("unknown_prefix|foo\n").is_err());

    let actual = BTreeSet::from([
        "window_dep|vmux_page".to_string(),
        "window_dep|vmux_ui".to_string(),
    ]);
    let allowed = BTreeSet::from(["window_dep|vmux_page".to_string()]);
    let unexpected = evaluate_exact_ratchet(&actual, &allowed, "window");
    assert_eq!(unexpected.len(), 1);
    assert!(unexpected[0].contains("window_dep|vmux_ui"));

    let stale = evaluate_exact_ratchet(&allowed, &actual, "window");
    assert_eq!(stale.len(), 1);
    assert!(stale[0].contains("stale baseline entry `window_dep|vmux_ui`"));

    let window_manifest = r#"
[package]
name = "vmux_window"

[dependencies]
page_alias = { package = "vmux_page", path = "../vmux_page" }

[target.'cfg(target_os = "macos")'.dependencies]
vmux_ui = { path = "../vmux_ui", optional = true }

[dev-dependencies]
vmux_test = { path = "../vmux_test" }
"#;
    assert_eq!(
        collect_window_forbidden_deps(window_manifest),
        BTreeSet::from([
            "window_dep|vmux_page".to_string(),
            "window_dep|vmux_ui".to_string(),
        ])
    );

    assert!(is_two_word_vmux_name("vmux_cli"));
    assert!(is_two_word_vmux_name("vmux_desktop"));
    assert!(is_two_word_vmux_name("vmux_tui"));
    assert!(!is_two_word_vmux_name("vmux_tui_app"));
    assert!(!is_two_word_vmux_name("vmux-tui"));
    assert!(!is_two_word_vmux_name("vmux_"));
    assert!(!is_two_word_vmux_name("other_app"));
}

fn collect_sdk_dependency_graph(root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let sdk_dir = root.join("crates/sdk");
    let mut raw = BTreeMap::new();
    for (crate_name, table, _) in read_direct_crate_manifests(&sdk_dir) {
        let deps = runtime_dependencies(&table);
        raw.insert(crate_name, deps);
    }

    let sdk_names: BTreeSet<String> = raw.keys().cloned().collect();
    let mut graph = BTreeMap::new();
    for (crate_name, deps) in raw {
        let internal: BTreeSet<String> = deps
            .into_iter()
            .filter(|dep| dep != &crate_name && sdk_names.contains(dep))
            .collect();
        graph.insert(crate_name, internal);
    }
    graph
}

fn check_no_sdk_crate_depends_on_facade(graph: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    let mut violations = Vec::new();
    for (crate_name, deps) in graph {
        if crate_name != SDK_FACADE_CRATE && deps.contains(SDK_FACADE_CRATE) {
            violations.push(format!(
                "{crate_name}: SDK crate must not depend on facade crate `{SDK_FACADE_CRATE}`"
            ));
        }
    }
    violations
}

fn compute_sdk_depths(
    graph: &BTreeMap<String, BTreeSet<String>>,
) -> Result<BTreeMap<String, usize>, String> {
    let mut memo = BTreeMap::new();
    let mut visiting = BTreeSet::new();
    for crate_name in graph.keys() {
        if crate_name == SDK_FACADE_CRATE {
            continue;
        }
        compute_depth_dfs(crate_name, graph, &mut visiting, &mut memo)?;
    }
    Ok(memo)
}

fn compute_depth_dfs(
    node: &str,
    graph: &BTreeMap<String, BTreeSet<String>>,
    visiting: &mut BTreeSet<String>,
    memo: &mut BTreeMap<String, usize>,
) -> Result<usize, String> {
    if let Some(&depth) = memo.get(node) {
        return Ok(depth);
    }
    if !visiting.insert(node.to_string()) {
        return Err(format!(
            "cycle detected in SDK Cargo DAG involving `{node}`"
        ));
    }
    let mut best = 0;
    if let Some(deps) = graph.get(node) {
        for dep in deps {
            if dep == SDK_FACADE_CRATE || !graph.contains_key(dep) {
                continue;
            }
            let child_depth = compute_depth_dfs(dep, graph, visiting, memo)?;
            best = best.max(child_depth + 1);
        }
    }
    visiting.remove(node);
    memo.insert(node.to_string(), best);
    Ok(best)
}

fn longest_sdk_path(
    node: &str,
    graph: &BTreeMap<String, BTreeSet<String>>,
    depths: &BTreeMap<String, usize>,
) -> String {
    let mut path = vec![node.to_string()];
    let mut current = node.to_string();
    loop {
        let current_depth = depths.get(&current).copied().unwrap_or(0);
        if current_depth == 0 {
            break;
        }
        let next = graph.get(&current).and_then(|deps| {
            deps.iter()
                .find(|dep| depths.get(dep.as_str()).copied() == Some(current_depth - 1))
                .cloned()
        });
        let Some(next_node) = next else {
            break;
        };
        path.push(next_node.clone());
        current = next_node;
    }
    path.join(" -> ")
}

fn evaluate_sdk_depth_ratchet(
    depths: &BTreeMap<String, usize>,
    graph: &BTreeMap<String, BTreeSet<String>>,
    baseline: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for (crate_name, &depth) in depths {
        if depth <= MAX_SDK_DEPTH {
            continue;
        }
        let path = longest_sdk_path(crate_name, graph, depths);
        match baseline.get(crate_name).copied() {
            None => violations.push(format!(
                "{crate_name}: SDK DAG depth is {depth} (max {MAX_SDK_DEPTH}; path: {path})"
            )),
            Some(allowed) if depth > allowed => violations.push(format!(
                "{crate_name}: SDK DAG depth regressed from {allowed} to {depth} (max {MAX_SDK_DEPTH}; path: {path})"
            )),
            Some(allowed) if depth < allowed => violations.push(format!(
                "stale baseline `sdk_depth|{crate_name}|{allowed}`: current depth is {depth}; ratchet down in {BASELINE_REL_PATH}"
            )),
            Some(_) => {}
        }
    }
    for (crate_name, &allowed) in baseline {
        let current_depth = depths.get(crate_name).copied().unwrap_or(0);
        if current_depth <= MAX_SDK_DEPTH {
            violations.push(format!(
                "stale baseline `sdk_depth|{crate_name}|{allowed}`: crate is now within budget <= {MAX_SDK_DEPTH} (current: {current_depth}); remove from {BASELINE_REL_PATH}"
            ));
        }
    }
    violations
}

fn collect_window_forbidden_deps(manifest_source: &str) -> BTreeSet<String> {
    let table: toml::Table = toml::from_str(manifest_source).expect("parse vmux_window/Cargo.toml");
    let deps = runtime_dependencies(&table);
    let mut found = BTreeSet::new();
    for &forbidden in FORBIDDEN_WINDOW_DEPS {
        if deps.contains(forbidden) {
            found.insert(format!("window_dep|{forbidden}"));
        }
    }
    found
}

fn collect_cef_isolation_findings(root: &Path) -> BTreeSet<String> {
    let mut findings = BTreeSet::new();
    let patches_dir = root.join("patches");
    let mut cef_crate_dirs = Vec::new();

    if let Ok(entries) = fs::read_dir(&patches_dir) {
        let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if !name.starts_with("bevy_cef") {
                continue;
            }
            let rel = format!("patches/{name}");
            findings.insert(format!("cef_legacy|patch_dir:{rel}"));
            let manifest_path = path.join("Cargo.toml");
            if let Ok(source) = fs::read_to_string(&manifest_path)
                && let Ok(table) = toml::from_str::<toml::Table>(&source)
                && package_name(&table) == Some("vmux_cef")
            {
                cef_crate_dirs.push((rel, table));
            }
        }
    }

    let sdk_cef_manifest = root.join("crates/sdk/vmux_cef/Cargo.toml");
    if sdk_cef_manifest.is_file() {
        let source = fs::read_to_string(&sdk_cef_manifest).expect("read vmux_cef/Cargo.toml");
        let table: toml::Table = toml::from_str(&source).expect("parse vmux_cef/Cargo.toml");
        cef_crate_dirs.push(("crates/sdk/vmux_cef".to_string(), table));
    }

    let root_manifest = fs::read_to_string(root.join("Cargo.toml")).expect("read root Cargo.toml");
    let root_table: toml::Table = toml::from_str(&root_manifest).expect("parse root Cargo.toml");
    if let Some(ws_deps) = root_table
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|ws| ws.get("dependencies"))
        .and_then(toml::Value::as_table)
    {
        for (key, spec) in ws_deps {
            let points_to_patch = spec
                .as_table()
                .and_then(|tbl| tbl.get("path"))
                .and_then(toml::Value::as_str)
                .is_some_and(|path| path.starts_with("patches/bevy_cef"));
            if key == "bevy_cef" || points_to_patch {
                findings.insert(format!("cef_legacy|workspace_dep:{key}"));
            }
        }
    }

    let product_crates = collect_all_product_crate_names(&root.join("crates/product"));
    for (rel_dir, table) in cef_crate_dirs {
        let lib_name = table
            .get("lib")
            .and_then(toml::Value::as_table)
            .and_then(|lib| lib.get("name"))
            .and_then(toml::Value::as_str);
        if lib_name == Some("bevy_cef") {
            findings.insert(format!("cef_legacy|lib_name:{rel_dir}:bevy_cef"));
        }
        let runtime_deps = runtime_dependencies(&table);
        for &forbidden in FORBIDDEN_CEF_DEPS {
            if runtime_deps.contains(forbidden) {
                findings.insert(format!("cef_legacy|dep:{rel_dir}:{forbidden}"));
            }
        }
        for dep in all_dependencies(&table) {
            if product_crates.contains(&dep) {
                findings.insert(format!("cef_product_dep|{rel_dir}->{dep}"));
            }
        }
    }
    findings
}

fn collect_product_infra_feature_edges(root: &Path) -> BTreeSet<String> {
    let feature_manifests = read_direct_crate_manifests(&root.join("crates/product/feature"));
    let feature_names: BTreeSet<String> = feature_manifests
        .iter()
        .map(|(name, _, _)| name.clone())
        .collect();
    let mut findings = BTreeSet::new();

    for (crate_name, table, _) in read_direct_crate_manifests(&root.join("crates/product")) {
        if crate_name == "vmux_app" {
            continue;
        }
        for dep in runtime_dependencies(&table) {
            if feature_names.contains(&dep) {
                findings.insert(format!("product_infra_dep|{crate_name}->{dep}"));
            }
        }
    }

    for (crate_name, table, _) in feature_manifests {
        if runtime_dependencies(&table).contains("vmux_browser") {
            findings.insert(format!("feature_browser_dep|{crate_name}->vmux_browser"));
        }
    }
    findings
}

fn collect_user_app_layout_findings(root: &Path) -> BTreeSet<String> {
    let mut findings = BTreeSet::new();

    for (pkg_name, _, dir_name) in read_direct_crate_manifests(&root.join("crates/product/app")) {
        if !is_two_word_vmux_name(&pkg_name)
            || !is_two_word_vmux_name(&dir_name)
            || pkg_name != dir_name
        {
            findings.insert(format!("user_app_name|{dir_name}:{pkg_name}"));
        }
    }

    let product_dir = root.join("crates/product");
    for (pkg_name, table, dir_name) in read_direct_crate_manifests(&product_dir) {
        if dir_name == "vmux_app" {
            continue;
        }
        let crate_dir = product_dir.join(&dir_name);
        let is_user_app = dir_name == "vmux_tui"
            || pkg_name.ends_with("_app")
            || pkg_name.ends_with("-app")
            || has_binary_target(&crate_dir, &table);
        if is_user_app {
            findings.insert(format!("user_app_location|crates/product/{dir_name}"));
            if !is_two_word_vmux_name(&pkg_name) {
                findings.insert(format!("user_app_name|{pkg_name}"));
            }
        }
    }

    for (pkg_name, _, dir_name) in read_direct_crate_manifests(&root.join("crates/product/feature"))
    {
        if pkg_name.ends_with("_app") || pkg_name.ends_with("-app") {
            findings.insert(format!(
                "user_app_location|crates/product/feature/{dir_name}"
            ));
        }
    }

    findings
}

fn is_two_word_vmux_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix("vmux_") else {
        return false;
    };
    !suffix.is_empty()
        && suffix
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
}

fn has_binary_target(crate_dir: &Path, table: &toml::Table) -> bool {
    if table
        .get("bin")
        .and_then(toml::Value::as_array)
        .is_some_and(|bins| !bins.is_empty())
    {
        return true;
    }
    crate_dir.join("src/main.rs").is_file() || crate_dir.join("src/bin").is_dir()
}

fn read_direct_crate_manifests(dir: &Path) -> Vec<(String, toml::Table, String)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    let mut manifests = Vec::new();
    for path in paths {
        if !path.is_dir() {
            continue;
        }
        let Some(dir_name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let manifest_path = path.join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let content = fs::read_to_string(&manifest_path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", manifest_path.display()));
        let table: toml::Table = toml::from_str(&content)
            .unwrap_or_else(|error| panic!("failed to parse {}: {error}", manifest_path.display()));
        let Some(pkg) = package_name(&table) else {
            continue;
        };
        manifests.push((pkg.to_string(), table, dir_name.to_string()));
    }
    manifests
}

fn collect_all_product_crate_names(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    visit_crate_names(dir, &mut names);
    names
}

fn visit_crate_names(dir: &Path, names: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if matches!(name, "target" | "node_modules") {
                continue;
            }
            visit_crate_names(&path, names);
            continue;
        }
        if name != "Cargo.toml" {
            continue;
        }
        if let Ok(content) = fs::read_to_string(&path)
            && let Ok(table) = toml::from_str::<toml::Table>(&content)
            && let Some(pkg) = package_name(&table)
        {
            names.insert(pkg.to_string());
        }
    }
}

fn package_name(table: &toml::Table) -> Option<&str> {
    table
        .get("package")
        .and_then(toml::Value::as_table)
        .and_then(|pkg| pkg.get("name"))
        .and_then(toml::Value::as_str)
}

fn runtime_dependencies(table: &toml::Table) -> BTreeSet<String> {
    collect_section_dependencies(table, &["dependencies"])
}

fn all_dependencies(table: &toml::Table) -> BTreeSet<String> {
    collect_section_dependencies(
        table,
        &["dependencies", "dev-dependencies", "build-dependencies"],
    )
}

fn collect_section_dependencies(table: &toml::Table, sections: &[&str]) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    for &section in sections {
        if let Some(dep_table) = table.get(section).and_then(toml::Value::as_table) {
            record_dep_names(dep_table, &mut deps);
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target_table in targets.values().filter_map(toml::Value::as_table) {
            for &section in sections {
                if let Some(dep_table) = target_table.get(section).and_then(toml::Value::as_table) {
                    record_dep_names(dep_table, &mut deps);
                }
            }
        }
    }
    deps
}

fn record_dep_names(section: &toml::Table, out: &mut BTreeSet<String>) {
    for (key, spec) in section {
        let name = spec
            .as_table()
            .and_then(|tbl| tbl.get("package"))
            .and_then(toml::Value::as_str)
            .unwrap_or(key.as_str());
        out.insert(name.to_string());
    }
}

fn baseline_entries_with_prefixes(
    entries: &BTreeSet<String>,
    prefixes: &[&str],
) -> BTreeSet<String> {
    entries
        .iter()
        .filter(|entry| prefixes.iter().any(|prefix| entry.starts_with(prefix)))
        .cloned()
        .collect()
}

fn evaluate_exact_ratchet(
    actual: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
    label: &str,
) -> Vec<String> {
    let mut violations = Vec::new();
    for item in actual.difference(allowed) {
        violations.push(format!("unexpected {label} violation: `{item}`"));
    }
    for item in allowed.difference(actual) {
        violations.push(format!(
            "stale baseline entry `{item}` (remove from {BASELINE_REL_PATH})"
        ));
    }
    violations
}

fn evaluate_baseline_growth(current: &DagBaseline, base: &DagBaseline) -> Vec<String> {
    let mut violations = Vec::new();
    for (crate_name, &depth) in &current.sdk_depths {
        match base.sdk_depths.get(crate_name).copied() {
            None => violations.push(format!(
                "sdk_depth|{crate_name}|{depth}: new baseline entry is forbidden"
            )),
            Some(base_depth) if depth > base_depth => violations.push(format!(
                "sdk_depth|{crate_name}: baseline depth increased from {base_depth} to {depth}"
            )),
            Some(_) => {}
        }
    }
    for entry in current.entries.difference(&base.entries) {
        violations.push(format!("{entry}: new baseline entry is forbidden"));
    }
    violations
}

fn read_baseline(path: &Path) -> DagBaseline {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
    parse_baseline(&text).unwrap_or_else(|error| panic!("invalid {}: {error}", path.display()))
}

fn parse_baseline(content: &str) -> Result<DagBaseline, String> {
    let mut baseline = DagBaseline::default();
    let mut previous: Option<&str> = None;

    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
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

        if let Some(rest) = line.strip_prefix("sdk_depth|") {
            let Some((crate_name, depth_str)) = rest.split_once('|') else {
                return Err(format!(
                    "line {}: invalid sdk_depth entry `{line}` (expected `sdk_depth|<crate>|<depth>`)",
                    index + 1
                ));
            };
            if crate_name.is_empty() || depth_str.contains('|') {
                return Err(format!(
                    "line {}: invalid sdk_depth entry `{line}`",
                    index + 1
                ));
            }
            let depth: usize = depth_str.parse().map_err(|_| {
                format!(
                    "line {}: invalid depth `{depth_str}` in `{line}`",
                    index + 1
                )
            })?;
            if depth <= MAX_SDK_DEPTH {
                return Err(format!(
                    "line {}: sdk_depth baseline entry must exceed budget {MAX_SDK_DEPTH} (`{line}`)",
                    index + 1
                ));
            }
            if baseline
                .sdk_depths
                .insert(crate_name.to_string(), depth)
                .is_some()
            {
                return Err(format!(
                    "line {}: duplicate sdk_depth crate `{crate_name}`",
                    index + 1
                ));
            }
            continue;
        }

        if EXACT_ENTRY_PREFIXES
            .iter()
            .any(|prefix| line.starts_with(prefix) && line.len() > prefix.len())
        {
            baseline.entries.insert(line.to_string());
            continue;
        }

        return Err(format!(
            "line {}: unrecognized baseline entry `{line}`",
            index + 1
        ));
    }

    Ok(baseline)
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
