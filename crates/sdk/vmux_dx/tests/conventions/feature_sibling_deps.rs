use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use super::Workspace;

const FEATURE_SIBLING_BASELINE_REL_PATH: &str =
    "crates/sdk/vmux_dx/tests/conventions/feature_sibling_deps.baseline";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FeatureSiblingDepKind {
    Optional,
    Required,
}

impl FeatureSiblingDepKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Optional => "optional",
            Self::Required => "required",
        }
    }

    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Required, _) | (_, Self::Required) => Self::Required,
            (Self::Optional, Self::Optional) => Self::Optional,
        }
    }
}

#[test]
fn feature_crates_do_not_add_or_retain_stale_sibling_dependencies() {
    let root = Workspace::current().0;
    let baseline_path = root.join(FEATURE_SIBLING_BASELINE_REL_PATH);
    let baseline_text = std::fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let baseline = parse_feature_sibling_baseline(&baseline_text)
        .expect("valid feature_sibling_deps.baseline");
    let current = collect_feature_sibling_deps(&root);
    let required_edges: Vec<String> = current
        .iter()
        .filter(|(_, kind)| **kind == FeatureSiblingDepKind::Required)
        .map(|((source, target), _)| format!("{source} -> {target} (required)"))
        .collect();
    assert!(
        required_edges.is_empty(),
        "required sibling feature dependencies under crates/product/feature/* are permanently forbidden (VMX-1001):\n{}",
        required_edges.join("\n")
    );
    let layout_edges: Vec<String> = current
        .iter()
        .filter(|((_, target), _)| target == "vmux_layout")
        .map(|((source, target), kind)| format!("{source} -> {target} ({})", kind.as_str()))
        .collect();
    assert!(
        layout_edges.is_empty(),
        "sibling feature dependencies targeting vmux_layout are permanently forbidden (VMX-1001 Wave C1):\n{}",
        layout_edges.join("\n")
    );
    let violations = evaluate_feature_sibling_ratchet(&current, &baseline);

    assert!(
        violations.is_empty(),
        "feature crates under crates/product/feature/* must not add new sibling feature runtime dependencies, upgrade optional edges to required, or retain stale entries in {FEATURE_SIBLING_BASELINE_REL_PATH} (VMX-1001):\n{}",
        violations.join("\n")
    );
}

#[test]
fn feature_sibling_deps_baseline_is_sorted_valid_and_does_not_grow() {
    let root = Workspace::current().0;
    let baseline_path = root.join(FEATURE_SIBLING_BASELINE_REL_PATH);
    let current_text = std::fs::read_to_string(&baseline_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", baseline_path.display());
    });
    let current =
        parse_feature_sibling_baseline(&current_text).expect("valid feature_sibling_deps.baseline");
    let required_baseline: Vec<String> = current
        .iter()
        .filter(|(_, kind)| **kind == FeatureSiblingDepKind::Required)
        .map(|((source, target), _)| format!("{source}|{target}|required"))
        .collect();
    assert!(
        required_baseline.is_empty(),
        "{FEATURE_SIBLING_BASELINE_REL_PATH} is permanently locked at 0 `|required` entries (VMX-1001):\n{}",
        required_baseline.join("\n")
    );

    if let Some(base_text) = load_base_file(&root, FEATURE_SIBLING_BASELINE_REL_PATH) {
        let base = parse_feature_sibling_baseline(&base_text)
            .expect("valid base feature_sibling_deps.baseline");
        let added = evaluate_feature_sibling_baseline_growth(&current, &base);
        assert!(
            added.is_empty(),
            "do not add or upgrade entries in {FEATURE_SIBLING_BASELINE_REL_PATH}; this baseline is shrink-only:\n{}",
            added.join("\n")
        );
    }
}

#[test]
fn feature_sibling_deps_extraction_handles_dependencies_targets_optional_and_renames() {
    let mut manifests = BTreeMap::from([(
        "vmux_alpha".to_string(),
        r#"
[package]
name = "vmux_alpha"

[dependencies]
vmux_beta = { path = "../vmux_beta" }
vmux_gamma = { path = "../vmux_gamma", optional = true }
delta_alias = { package = "vmux_delta", path = "../vmux_delta", optional = true }
vmux_alpha = { path = "." }
vmux_ecs = { path = "../../../sdk/vmux_ecs" }

[target.'cfg(target_os = "macos")'.dependencies]
vmux_gamma = { path = "../vmux_gamma" }
vmux_epsilon = { path = "../vmux_epsilon", optional = true }

[dev-dependencies]
vmux_zeta = { path = "../vmux_zeta" }

[target.'cfg(unix)'.dev-dependencies]
vmux_eta = { path = "../vmux_eta" }
"#
        .to_string(),
    )]);
    for peer in [
        "vmux_beta",
        "vmux_gamma",
        "vmux_delta",
        "vmux_epsilon",
        "vmux_zeta",
        "vmux_eta",
    ] {
        manifests.insert(peer.to_string(), format!("[package]\nname = \"{peer}\"\n"));
    }

    let expected = parse_feature_sibling_baseline(
        "vmux_alpha|vmux_beta|required\n\
         vmux_alpha|vmux_delta|optional\n\
         vmux_alpha|vmux_epsilon|optional\n\
         vmux_alpha|vmux_gamma|required\n",
    )
    .expect("valid expected edges");
    assert_eq!(extract_feature_sibling_deps(&manifests), expected);
}

#[test]
fn feature_sibling_deps_ratchet_enforces_monotonic_shrink_and_downgrades() {
    let baseline = parse_feature_sibling_baseline(
        "vmux_a|vmux_b|required\n\
         vmux_a|vmux_c|optional\n\
         vmux_b|vmux_c|optional\n",
    )
    .expect("valid baseline");

    assert!(evaluate_feature_sibling_ratchet(&baseline, &baseline).is_empty());

    let regressed = parse_feature_sibling_baseline(
        "vmux_a|vmux_b|required\n\
         vmux_a|vmux_c|required\n\
         vmux_b|vmux_c|optional\n\
         vmux_c|vmux_d|optional\n",
    )
    .expect("valid regressed edges");
    let regressed_violations = evaluate_feature_sibling_ratchet(&regressed, &baseline);
    assert_eq!(regressed_violations.len(), 2);
    assert!(
        regressed_violations
            .iter()
            .any(|v| v.contains("vmux_a -> vmux_c") && v.contains("upgraded"))
    );
    assert!(
        regressed_violations
            .iter()
            .any(|v| v.contains("vmux_c -> vmux_d") && v.contains("new sibling"))
    );

    let shrunk = parse_feature_sibling_baseline(
        "vmux_a|vmux_b|optional\n\
         vmux_a|vmux_c|optional\n",
    )
    .expect("valid shrunk edges");
    let stale_violations = evaluate_feature_sibling_ratchet(&shrunk, &baseline);
    assert_eq!(stale_violations.len(), 2);
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("vmux_a -> vmux_b") && v.contains("stale"))
    );
    assert!(
        stale_violations
            .iter()
            .any(|v| v.contains("vmux_b -> vmux_c") && v.contains("stale"))
    );

    assert!(evaluate_feature_sibling_ratchet(&shrunk, &shrunk).is_empty());
    assert!(evaluate_feature_sibling_baseline_growth(&shrunk, &baseline).is_empty());

    let growth_violations = evaluate_feature_sibling_baseline_growth(&regressed, &baseline);
    assert_eq!(growth_violations.len(), 2);
    assert!(
        growth_violations
            .iter()
            .any(|v| v.contains("vmux_a|vmux_c") && v.contains("upgraded"))
    );
    assert!(
        growth_violations
            .iter()
            .any(|v| v.contains("vmux_c|vmux_d") && v.contains("new baseline entry"))
    );

    assert!(
        parse_feature_sibling_baseline("vmux_b|vmux_c|optional\nvmux_a|vmux_c|optional\n").is_err()
    );
    assert!(
        parse_feature_sibling_baseline("vmux_a|vmux_b|optional\nvmux_a|vmux_b|required\n").is_err()
    );
    assert!(parse_feature_sibling_baseline("vmux_a|vmux_a|optional\n").is_err());
    assert!(parse_feature_sibling_baseline("vmux_a|vmux_b|dev\n").is_err());
    assert!(parse_feature_sibling_baseline("vmux_a|vmux_b\n").is_err());
}

fn collect_feature_sibling_deps(root: &Path) -> BTreeMap<(String, String), FeatureSiblingDepKind> {
    let feature_root = root.join("crates/product/feature");
    let entries = std::fs::read_dir(&feature_root).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", feature_root.display());
    });
    let mut manifests = BTreeMap::new();
    for entry in entries.flatten() {
        let manifest_path = entry.path().join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let source = std::fs::read_to_string(&manifest_path).unwrap_or_else(|error| {
            panic!("failed to read {}: {error}", manifest_path.display());
        });
        let table: toml::Table = toml::from_str(&source).unwrap_or_else(|error| {
            panic!("failed to parse {}: {error}", manifest_path.display());
        });
        let crate_name = table
            .get("package")
            .and_then(toml::Value::as_table)
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("missing package.name in {}", manifest_path.display()));
        manifests.insert(crate_name.to_string(), source);
    }
    extract_feature_sibling_deps(&manifests)
}

fn extract_feature_sibling_deps(
    manifests: &BTreeMap<String, String>,
) -> BTreeMap<(String, String), FeatureSiblingDepKind> {
    let feature_crates: BTreeSet<&str> = manifests.keys().map(String::as_str).collect();
    let mut edges: BTreeMap<(String, String), FeatureSiblingDepKind> = BTreeMap::new();
    for (source_crate, manifest_source) in manifests {
        let table: toml::Table = toml::from_str(manifest_source).unwrap_or_else(|error| {
            panic!("failed to parse Cargo.toml for `{source_crate}`: {error}");
        });
        if let Some(section) = table.get("dependencies").and_then(toml::Value::as_table) {
            record_sibling_dep_section(source_crate, section, &feature_crates, &mut edges);
        }
        if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
            for target_table in targets.values().filter_map(toml::Value::as_table) {
                if let Some(section) = target_table
                    .get("dependencies")
                    .and_then(toml::Value::as_table)
                {
                    record_sibling_dep_section(source_crate, section, &feature_crates, &mut edges);
                }
            }
        }
    }
    edges
}

fn record_sibling_dep_section(
    source_crate: &str,
    section: &toml::Table,
    feature_crates: &BTreeSet<&str>,
    edges: &mut BTreeMap<(String, String), FeatureSiblingDepKind>,
) {
    for (key, value) in section {
        let (target_crate, kind) = match value.as_table() {
            Some(dep_table) => {
                let target = dep_table
                    .get("package")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(key.as_str());
                let optional = dep_table
                    .get("optional")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false);
                let kind = if optional {
                    FeatureSiblingDepKind::Optional
                } else {
                    FeatureSiblingDepKind::Required
                };
                (target, kind)
            }
            None => (key.as_str(), FeatureSiblingDepKind::Required),
        };
        if target_crate == source_crate || !feature_crates.contains(target_crate) {
            continue;
        }
        let edge_key = (source_crate.to_string(), target_crate.to_string());
        edges
            .entry(edge_key)
            .and_modify(|existing| *existing = existing.merge(kind))
            .or_insert(kind);
    }
}

fn evaluate_feature_sibling_ratchet(
    current: &BTreeMap<(String, String), FeatureSiblingDepKind>,
    baseline: &BTreeMap<(String, String), FeatureSiblingDepKind>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for ((source, target), &actual) in current {
        match baseline.get(&(source.clone(), target.clone())).copied() {
            None => violations.push(format!(
                "{source} -> {target} ({}): new sibling feature dependency is forbidden",
                actual.as_str()
            )),
            Some(FeatureSiblingDepKind::Optional) if actual == FeatureSiblingDepKind::Required => {
                violations.push(format!(
                    "{source} -> {target}: sibling feature dependency upgraded from optional to required"
                ));
            }
            Some(FeatureSiblingDepKind::Required) if actual == FeatureSiblingDepKind::Optional => {
                violations.push(format!(
                    "{source} -> {target}: stale baseline kind (baseline allows required, manifest is optional); ratchet down to optional in {FEATURE_SIBLING_BASELINE_REL_PATH}"
                ));
            }
            Some(_) => {}
        }
    }
    for ((source, target), &allowed) in baseline {
        if !current.contains_key(&(source.clone(), target.clone())) {
            violations.push(format!(
                "{source} -> {target} ({}): stale baseline entry (edge removed); remove from {FEATURE_SIBLING_BASELINE_REL_PATH}",
                allowed.as_str()
            ));
        }
    }
    violations
}

fn evaluate_feature_sibling_baseline_growth(
    current: &BTreeMap<(String, String), FeatureSiblingDepKind>,
    base: &BTreeMap<(String, String), FeatureSiblingDepKind>,
) -> Vec<String> {
    let mut violations = Vec::new();
    for ((source, target), &kind) in current {
        match base.get(&(source.clone(), target.clone())).copied() {
            None => violations.push(format!(
                "{source}|{target}|{}: new baseline entry",
                kind.as_str()
            )),
            Some(FeatureSiblingDepKind::Optional) if kind == FeatureSiblingDepKind::Required => {
                violations.push(format!(
                    "{source}|{target}: baseline entry upgraded from optional to required"
                ));
            }
            Some(_) => {}
        }
    }
    violations
}

fn parse_feature_sibling_baseline(
    content: &str,
) -> Result<BTreeMap<(String, String), FeatureSiblingDepKind>, String> {
    let mut entries = BTreeMap::new();
    let mut previous: Option<(String, String)> = None;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 3 || parts[0].is_empty() || parts[1].is_empty() {
            return Err(format!(
                "line {}: invalid baseline entry `{line}` (expected `<source_crate>|<target_crate>|<required|optional>`)",
                index + 1
            ));
        }
        if parts[0] == parts[1] {
            return Err(format!(
                "line {}: self-dependency `{}` is invalid in `{line}`",
                index + 1,
                parts[0]
            ));
        }
        let kind = match parts[2] {
            "required" => FeatureSiblingDepKind::Required,
            "optional" => FeatureSiblingDepKind::Optional,
            other => {
                return Err(format!(
                    "line {}: invalid dependency kind `{other}` in `{line}` (expected `required` or `optional`)",
                    index + 1
                ));
            }
        };
        let key = (parts[0].to_string(), parts[1].to_string());
        if let Some(prev) = &previous
            && key <= *prev
        {
            return Err(format!(
                "line {}: baseline must be strictly sorted and deduplicated (`{}|{}` after `{}|{}`)",
                index + 1,
                key.0,
                key.1,
                prev.0,
                prev.1
            ));
        }
        previous = Some(key.clone());
        entries.insert(key, kind);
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
