use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::str::FromStr;

use tempfile::TempDir;

use super::{
    ArchitectureRule, ArchitectureSpec, BaselineCounts, BaselineSet, CrossCrateSystemSetsRule,
    ForbidBuildScriptCfgsRule, ForbidCfgFeaturesRule, ForbidDepsRule, LayerKind, LayerSpec,
    Ratchet, RatchetConfig, RatchetViolationKind, RuleSpec, WorkspaceAuditor,
};

struct SyntheticWorkspace(TempDir);

impl SyntheticWorkspace {
    fn new() -> Self {
        Self(TempDir::new().expect("tempdir"))
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.root().join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(path, content).expect("write fixture file");
    }
}

#[test]
fn architecture_spec_round_trips_typed_ron() {
    let spec = ArchitectureSpec {
        layers: LayerSpec {
            sdk: vec!["crates/core".into()],
            features: vec!["crates/modules/*".into()],
            apps: vec!["crates/apps/*".into()],
            drivers: vec!["**/src/driver/**".into(), "**/src/driver.rs".into()],
        },
        baselines_dir: ".arch/baselines".into(),
        rules: vec![RuleSpec {
            rule_id: "plugin_bootstrap".into(),
            baseline: Some("plugin_bootstrap.baseline".into()),
            retired: false,
            layers: vec![LayerKind::Sdk, LayerKind::Features],
            crate_globs: Vec::new(),
            exclude_globs: Vec::new(),
        }],
        forbid_deps: vec![ForbidDepsRule {
            rule_id: "modules_no_app_deps".into(),
            from_crate: None,
            from_crates: Vec::new(),
            from_layer: Some(LayerKind::Features),
            from_globs: Vec::new(),
            deny_crates: vec!["acme_game".into(), "acme_debug".into()],
            deny_layers: vec![LayerKind::Apps],
            deny_globs: Vec::new(),
            allow_optional: true,
            baseline: Some("forbid_deps.baseline".into()),
            retired: false,
        }],
        architecture_rules: vec![
            ArchitectureRule::ForbidCfgFeatures(ForbidCfgFeaturesRule {
                rule_id: "core_no_product_cfg".into(),
                crate_globs: vec!["crates/core/*".into()],
                layers: vec![LayerKind::Sdk],
                exclude_globs: Vec::new(),
                forbid_features: vec!["proprietary".into()],
                check_manifests: true,
                check_sources: true,
                baseline: Some("core_cfg.baseline".into()),
                retired: false,
            }),
            ArchitectureRule::ForbidBuildScriptCfgs(ForbidBuildScriptCfgsRule {
                rule_id: "no_custom_build_cfgs".into(),
                crate_globs: vec!["crates/*".into()],
                layers: Vec::new(),
                exclude_globs: Vec::new(),
                forbid_cfgs: vec!["host".into(), "ui".into()],
                baseline: None,
                retired: true,
            }),
            ArchitectureRule::CrossCrateSystemSets(CrossCrateSystemSetsRule {
                rule_id: "sibling_system_sets".into(),
                crate_globs: vec!["crates/modules/*".into()],
                layers: Vec::new(),
                exclude_globs: Vec::new(),
                allow_target_crates: vec!["acme_core".into()],
                baseline: Some("system_sets.baseline".into()),
                retired: false,
            }),
        ],
    };
    let encoded = ron::ser::to_string_pretty(&spec, ron::ser::PrettyConfig::default())
        .expect("serialize spec");
    let decoded = ArchitectureSpec::from_str(&encoded).expect("parse round-trip spec");
    assert_eq!(decoded, spec);
}

#[test]
fn architecture_spec_rejects_duplicate_rule_ids_and_unsafe_paths() {
    let duplicate = r#"
(
    layers: (sdk: ["crates/core"]),
    baselines_dir: ".arch/baselines",
    rules: [
        (rule_id: "plugin_bootstrap"),
    ],
    forbid_deps: [
        (rule_id: "plugin_bootstrap", deny_crates: ["acme_game"]),
    ],
)
"#;
    assert!(ArchitectureSpec::from_str(duplicate).is_err());

    let traversal = r#"
(
    layers: (sdk: ["crates/core"]),
    baselines_dir: "../escape",
    rules: [],
    forbid_deps: [],
)
"#;
    assert!(ArchitectureSpec::from_str(traversal).is_err());
}

#[test]
fn ratchet_enforces_subset_shrink_only_and_retirement() {
    let baseline = BaselineSet::from_str("a|x\nb|y\n").expect("valid baseline");
    let ratchet = Ratchet::new(RatchetConfig {
        rule_id: "sample_rule".into(),
        baseline_rel_path: None,
        retired: false,
    });

    let shrunk_current = BTreeSet::from(["a|x".to_string()]);
    let shrunk_outcome = ratchet.evaluate(&shrunk_current, Some(baseline.entries()), None);
    assert!(shrunk_outcome.is_ok(), "{shrunk_outcome:?}");
    assert_eq!(shrunk_outcome.current_count, 1);
    assert_eq!(shrunk_outcome.baseline_count, 2);

    let new_violation_current = BTreeSet::from(["a|x".to_string(), "c|z".to_string()]);
    let new_outcome = ratchet.evaluate(&new_violation_current, Some(baseline.entries()), None);
    assert!(!new_outcome.is_ok());
    assert_eq!(new_outcome.violations.len(), 1);
    assert_eq!(
        new_outcome.violations[0].kind,
        RatchetViolationKind::NewViolation
    );
    assert_eq!(new_outcome.violations[0].key, "c|z");

    let grown_baseline = BaselineSet::from_str("a|x\nb|y\nc|z\n").expect("grown baseline");
    let growth_outcome = ratchet.evaluate(
        &new_violation_current,
        Some(grown_baseline.entries()),
        Some(baseline.entries()),
    );
    assert!(!growth_outcome.is_ok());
    assert_eq!(growth_outcome.violations.len(), 1);
    assert_eq!(
        growth_outcome.violations[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
    assert_eq!(growth_outcome.violations[0].key, "c|z");

    let retired = Ratchet::new(RatchetConfig {
        rule_id: "retired_rule".into(),
        baseline_rel_path: None,
        retired: true,
    });
    assert!(retired.evaluate(&BTreeSet::new(), None, None).is_ok());
    let retired_with_debt = retired.evaluate(&shrunk_current, Some(baseline.entries()), None);
    assert!(!retired_with_debt.is_ok());
    assert!(
        retired_with_debt
            .violations
            .iter()
            .any(|v| v.kind == RatchetViolationKind::RetiredNotEmpty)
    );
    assert!(
        retired_with_debt
            .violations
            .iter()
            .any(|v| v.kind == RatchetViolationKind::RetiredBaselinePresent)
    );
}

#[test]
fn baseline_set_rejects_unsorted_and_duplicate_entries() {
    assert!(BaselineSet::from_str("b\na\n").is_err());
    assert!(BaselineSet::from_str("a\na\n").is_err());
    let parsed = BaselineSet::from_str("\na\n\nb\n").expect("sorted with blanks");
    assert_eq!(parsed.len(), 2);
}

#[test]
fn baseline_counts_enforces_strict_ordering_and_shrink_only_counts() {
    let base = BaselineCounts::from_str("crates/a/src/lib.rs|3\ncrates/b/Cargo.toml\n")
        .expect("valid counted baseline");
    assert_eq!(base.entries().get("crates/a/src/lib.rs"), Some(&3));
    assert_eq!(base.entries().get("crates/b/Cargo.toml"), Some(&1));

    assert!(BaselineCounts::from_str("crates/b.rs|1\ncrates/a.rs|1\n").is_err());
    assert!(BaselineCounts::from_str("crates/a.rs|1\ncrates/a.rs|1\n").is_err());
    assert!(BaselineCounts::from_str("crates/a.rs|0\n").is_err());
    assert!(BaselineCounts::from_str("crates/a.rs|abc\n").is_err());

    let ratchet = Ratchet::new(RatchetConfig {
        rule_id: "counted_rule".into(),
        baseline_rel_path: None,
        retired: false,
    });
    let shrunk = BTreeMap::from([("crates/a/src/lib.rs".to_string(), 2usize)]);
    assert!(
        ratchet
            .evaluate_counted_map(&shrunk, Some(base.entries()), Some(base.entries()))
            .is_ok()
    );

    let grown_baseline =
        BaselineCounts::from_str("crates/a/src/lib.rs|4\ncrates/b/Cargo.toml\n").expect("grown");
    let growth = ratchet.evaluate_counted_map(
        &shrunk,
        Some(grown_baseline.entries()),
        Some(base.entries()),
    );
    assert!(!growth.is_ok());
    assert_eq!(growth.violations.len(), 1);
    assert_eq!(
        growth.violations[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
}

#[test]
fn synthetic_bevy_workspace_enforces_forbid_deps_optional_and_baseline_retirement() {
    let workspace = SyntheticWorkspace::new();
    workspace.write(
        "Cargo.toml",
        r#"
[workspace]
members = ["crates/core/acme_core", "crates/modules/acme_physics", "crates/modules/acme_render", "crates/apps/acme_game"]
"#,
    );
    workspace.write(
        "crates/core/acme_core/Cargo.toml",
        r#"
[package]
name = "acme_core"
version = "0.1.0"
edition = "2024"
"#,
    );
    workspace.write(
        "crates/modules/acme_physics/Cargo.toml",
        r#"
[package]
name = "acme_physics"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_core = { path = "../../core/acme_core" }
acme_debug = { path = "../../core/acme_debug", optional = true }
acme_render = { path = "../acme_render" }
"#,
    );
    workspace.write(
        "crates/modules/acme_render/Cargo.toml",
        r#"
[package]
name = "acme_render"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_core = { path = "../../core/acme_core" }
"#,
    );
    workspace.write(
        "crates/apps/acme_game/Cargo.toml",
        r#"
[package]
name = "acme_game"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_physics = { path = "../../modules/acme_physics" }
acme_render = { path = "../../modules/acme_render" }
"#,
    );
    workspace.write(
        ".arch/baselines/physics_deps.baseline",
        "crates/modules/acme_physics/Cargo.toml|acme_physics|acme_render\n",
    );
    workspace.write(
        "architecture.ron",
        r#"
(
    layers: (
        sdk: ["crates/core"],
        features: ["crates/modules"],
        apps: ["crates/apps"],
    ),
    baselines_dir: ".arch/baselines",
    rules: [],
    forbid_deps: [
        (
            rule_id: "modules_no_debug_or_render",
            from_layer: Some(Features),
            deny_crates: ["acme_debug", "acme_render"],
            allow_optional: true,
            baseline: Some("physics_deps.baseline"),
            retired: false,
        ),
    ],
)
"#,
    );

    let initial = WorkspaceAuditor::verify_workspace(workspace.root()).expect("audit initial");
    assert!(initial.is_ok(), "{}", initial.format_summary());

    workspace.write(
        "crates/modules/acme_render/Cargo.toml",
        r#"
[package]
name = "acme_render"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_core = { path = "../../core/acme_core" }
acme_debug = { path = "../../core/acme_debug" }
"#,
    );
    let with_new_dep = WorkspaceAuditor::verify_workspace(workspace.root()).expect("audit new dep");
    assert!(!with_new_dep.is_ok());
    let violations = with_new_dep.violations();
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].kind, RatchetViolationKind::NewViolation);
    assert_eq!(
        violations[0].key,
        "crates/modules/acme_render/Cargo.toml|acme_render|acme_debug"
    );

    workspace.write(
        "crates/modules/acme_render/Cargo.toml",
        r#"
[package]
name = "acme_render"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_core = { path = "../../core/acme_core" }
"#,
    );
    workspace.write(
        "crates/modules/acme_physics/Cargo.toml",
        r#"
[package]
name = "acme_physics"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_core = { path = "../../core/acme_core" }
acme_debug = { path = "../../core/acme_debug", optional = true }
"#,
    );
    let after_deleting_debt =
        WorkspaceAuditor::verify_workspace(workspace.root()).expect("audit deleted debt");
    assert!(
        after_deleting_debt.is_ok(),
        "{}",
        after_deleting_debt.format_summary()
    );
}

#[test]
fn synthetic_bevy_workspace_enforces_plugin_bootstrap_rule() {
    let workspace = SyntheticWorkspace::new();
    workspace.write(
        "crates/modules/acme_physics/src/lib.rs",
        r#"
use bevy_app::{App, Plugin as BevyPlugin};

pub struct PhysicsPlugin;

impl BevyPlugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CorePlugin<String>>() {
            app.add_plugins(CorePlugin::<String>::default());
        }
    }

    fn finish(&self, app: &mut App) {
        if app.is_plugin_added::<OptionalDebugPlugin>() {
            app.add_plugins(DebugBridgePlugin);
        }
    }
}
"#,
    );
    workspace.write(
        ".arch/baselines/plugin_bootstrap.baseline",
        "crates/modules/acme_physics/src/lib.rs|PhysicsPlugin|CorePlugin<String>\n",
    );
    workspace.write(
        "architecture.ron",
        r#"
(
    layers: (
        features: ["crates/modules"],
    ),
    baselines_dir: ".arch/baselines",
    rules: [
        (
            rule_id: "plugin_bootstrap",
            baseline: Some("plugin_bootstrap.baseline"),
            retired: false,
            layers: [Features],
        ),
    ],
    forbid_deps: [],
)
"#,
    );

    let baseline_ok = WorkspaceAuditor::verify_workspace(workspace.root()).expect("audit baseline");
    assert!(baseline_ok.is_ok(), "{}", baseline_ok.format_summary());

    workspace.write(
        "crates/modules/acme_physics/src/extra.rs",
        r#"
pub struct ExtraPlugin;

impl Plugin for ExtraPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
    }
}
"#,
    );
    let regression =
        WorkspaceAuditor::verify_workspace(workspace.root()).expect("audit regression");
    assert!(!regression.is_ok());
    let violations = regression.violations();
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].kind, RatchetViolationKind::NewViolation);
    assert_eq!(
        violations[0].key,
        "crates/modules/acme_physics/src/extra.rs|ExtraPlugin|TimePlugin"
    );
}

#[test]
fn synthetic_workspace_enforces_cfg_features_build_cfgs_and_cross_crate_system_sets() {
    let workspace = SyntheticWorkspace::new();
    workspace.write(
        "crates/core/acme_core/Cargo.toml",
        r#"
[package]
name = "acme_core"
version = "0.1.0"
edition = "2024"

[features]
proprietary = []
"#,
    );
    workspace.write(
        "crates/core/acme_core/src/lib.rs",
        r#"
#[cfg(feature = "proprietary")]
pub fn gated() {}

#[cfg(test)]
mod tests {
    #[cfg(feature = "proprietary")]
    fn allowed_in_test() {}
}
"#,
    );
    workspace.write(
        "crates/core/acme_core/build.rs",
        r#"
fn main() {
    println!("cargo::rustc-cfg=custom_host");
    cfg_aliases::cfg_aliases! {
        host: { unix },
    }
}
"#,
    );
    workspace.write(
        "crates/modules/acme_alpha/Cargo.toml",
        r#"
[package]
name = "acme_alpha"
version = "0.1.0"
edition = "2024"
"#,
    );
    workspace.write(
        "crates/modules/acme_alpha/src/lib.rs",
        r#"
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AlphaReadySet;
"#,
    );
    workspace.write(
        "crates/modules/acme_beta/Cargo.toml",
        r#"
[package]
name = "acme_beta"
version = "0.1.0"
edition = "2024"
"#,
    );
    workspace.write(
        "crates/modules/acme_beta/src/lib.rs",
        r#"
use acme_alpha::AlphaReadySet;

pub fn register() {
    let _ = AlphaReadySet;
}
"#,
    );
    workspace.write(
        ".arch/cfg.baseline",
        "crates/core/acme_core/Cargo.toml\ncrates/core/acme_core/src/lib.rs|1\n",
    );
    workspace.write(".arch/build.baseline", "crates/core/acme_core/build.rs\n");
    workspace.write(
        ".arch/sets.baseline",
        "crates/modules/acme_beta/src/lib.rs -> acme_alpha::AlphaReadySet\n",
    );
    workspace.write(
        "architecture.ron",
        r#"
(
    layers: (
        sdk: ["crates/core/*"],
        features: ["crates/modules/*"],
    ),
    baselines_dir: ".arch",
    architecture_rules: [
        ForbidCfgFeatures((
            rule_id: "core_no_proprietary",
            layers: [Sdk],
            forbid_features: ["proprietary"],
            check_manifests: true,
            check_sources: true,
            baseline: Some("cfg.baseline"),
            retired: false,
        )),
        ForbidBuildScriptCfgs((
            rule_id: "no_host_build_cfgs",
            layers: [Sdk],
            forbid_cfgs: ["host"],
            baseline: Some("build.baseline"),
            retired: false,
        )),
        CrossCrateSystemSets((
            rule_id: "no_sibling_sets",
            layers: [Features],
            baseline: Some("sets.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );

    let ok_report = WorkspaceAuditor::verify_workspace(workspace.root()).expect("baseline ok");
    assert!(ok_report.is_ok(), "{}", ok_report.format_summary());

    workspace.write(
        "crates/core/acme_core/src/extra.rs",
        r#"
#[cfg_attr(feature = "proprietary", allow(dead_code))]
pub fn extra() {}
"#,
    );
    let regressed = WorkspaceAuditor::verify_workspace(workspace.root()).expect("regressed");
    assert!(!regressed.is_ok());
    assert_eq!(regressed.violations().len(), 1);
    assert_eq!(
        regressed.violations()[0].key,
        "crates/core/acme_core/src/extra.rs"
    );
}
