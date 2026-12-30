use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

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
fn feature_crates_have_zero_sibling_feature_dependencies() {
    let root = Workspace::current().0;
    let baseline_path = root.join(FEATURE_SIBLING_BASELINE_REL_PATH);
    assert!(
        !baseline_path.exists(),
        "{FEATURE_SIBLING_BASELINE_REL_PATH} is permanently retired (VMX-1001); do not restore it"
    );

    let current = collect_feature_sibling_deps(&root);
    let violations: Vec<String> = current
        .iter()
        .map(|((source, target), kind)| format!("{source} -> {target} ({})", kind.as_str()))
        .collect();
    assert!(
        violations.is_empty(),
        "sibling product plugin runtime dependencies under crates/product/* are permanently locked at 0 (VMX-1001); lift shared contracts into crates/sdk/vmux_ecs, crates/sdk/vmux_api, or crates/sdk/vmux_manifest:\n{}",
        violations.join("\n")
    );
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

    let expected = BTreeMap::from([
        (
            ("vmux_alpha".to_string(), "vmux_beta".to_string()),
            FeatureSiblingDepKind::Required,
        ),
        (
            ("vmux_alpha".to_string(), "vmux_delta".to_string()),
            FeatureSiblingDepKind::Optional,
        ),
        (
            ("vmux_alpha".to_string(), "vmux_epsilon".to_string()),
            FeatureSiblingDepKind::Optional,
        ),
        (
            ("vmux_alpha".to_string(), "vmux_gamma".to_string()),
            FeatureSiblingDepKind::Required,
        ),
    ]);
    assert_eq!(extract_feature_sibling_deps(&manifests), expected);
}

fn collect_feature_sibling_deps(root: &Path) -> BTreeMap<(String, String), FeatureSiblingDepKind> {
    let product_root = root.join("crates/product");
    let entries = fs::read_dir(&product_root).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", product_root.display());
    });
    let mut manifests = BTreeMap::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if matches!(
            dir.file_name().and_then(|name| name.to_str()),
            Some("app" | "vmux_app" | "vmux_contract")
        ) {
            continue;
        }
        let manifest_path = dir.join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let source = fs::read_to_string(&manifest_path).unwrap_or_else(|error| {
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
