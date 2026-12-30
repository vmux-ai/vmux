#![deny(warnings)]

#[cfg(not(feature = "ci-syntax"))]
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;
#[cfg(not(feature = "ci-syntax"))]
use vmux_dx::ci::architecture::{
    ArchitectureRule, ForbidBuildScriptCfgsScanner, ForbidDepsScan, ForbidDepsScanner, Ratchet,
    RatchetConfig, RatchetOutcome,
};
use vmux_dx::ci::architecture::{
    AuditReport, RatchetViolation, RatchetViolationKind, WorkspaceAuditor,
};

struct WorkspaceRoot(PathBuf);

impl WorkspaceRoot {
    fn current() -> Self {
        let directory = env::current_dir().expect("current test directory");
        for path in directory.ancestors() {
            if path.join("Cargo.toml").is_file()
                && path.join("crates").is_dir()
                && path.join("architecture.ron").is_file()
            {
                return Self(path.to_path_buf());
            }
        }
        panic!("architecture test must run inside workspace with root architecture.ron");
    }
}

struct FixtureRepo(TempDir);

impl FixtureRepo {
    fn new() -> Self {
        Self(TempDir::new().expect("tempdir"))
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.root().join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent dirs");
        }
        fs::write(path, content).expect("write fixture file");
    }

    fn init_git_with_base_commit(&self) {
        self.git(&["init", "-b", "main"]);
        self.git(&["config", "user.name", "Architecture Test"]);
        self.git(&["config", "user.email", "arch@example.com"]);
        self.git(&["add", "."]);
        self.git(&["commit", "-m", "base"]);
        self.git(&["checkout", "-b", "feature"]);
    }

    fn git(&self, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(self.root())
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .status()
            .expect("run git");
        assert!(status.success(), "git {:?} failed", args);
    }
}

#[cfg(feature = "ci-syntax")]
#[test]
fn workspace_matches_root_architecture_ron() {
    let root = WorkspaceRoot::current().0;
    let report = AuditReport::try_from(root.as_path()).expect("audit workspace");
    assert!(
        bool::from(&report),
        "root architecture.ron violations:\n{}",
        report
    );
    assert_eq!(report.outcomes.len(), 16);
}

#[cfg(not(feature = "ci-syntax"))]
#[test]
fn workspace_non_syntax_rules_match_root_architecture_ron() {
    let root = WorkspaceRoot::current().0;
    let auditor = WorkspaceAuditor::try_from(root.as_path()).expect("load root architecture.ron");
    let spec = &auditor.spec;
    assert!(!spec.forbid_deps.is_empty());

    let dep_scanner =
        ForbidDepsScanner::try_from((root.as_path(), &spec.layers)).expect("dep scanner");
    for rule in &spec.forbid_deps {
        let dir = spec.baselines_dir.trim().trim_end_matches('/');
        let ratchet = Ratchet::from(RatchetConfig {
            rule_id: rule.rule_id.clone(),
            baseline_rel_path: rule.baseline.as_deref().map(|file| {
                let file = file.trim().trim_start_matches('/');
                if dir.is_empty() {
                    file.to_string()
                } else {
                    format!("{dir}/{file}")
                }
            }),
            retired: rule.retired,
        });
        let found =
            BTreeSet::try_from(ForbidDepsScan(&dep_scanner, rule)).expect("scan forbid_deps");
        let outcome = RatchetOutcome::from((&ratchet, root.as_path(), &found));
        assert!(
            outcome.violations.is_empty(),
            "forbid_deps violation: {outcome:?}"
        );
    }

    for rule in &spec.architecture_rules {
        if let ArchitectureRule::ForbidBuildScriptCfgs(build_rule) = rule {
            let scanner =
                ForbidBuildScriptCfgsScanner::try_from((root.as_path(), &spec.layers, build_rule))
                    .expect("build script scanner");
            let dir = spec.baselines_dir.trim().trim_end_matches('/');
            let ratchet = Ratchet::from(RatchetConfig {
                rule_id: build_rule.rule_id.clone(),
                baseline_rel_path: build_rule.baseline.as_deref().map(|file| {
                    let file = file.trim().trim_start_matches('/');
                    if dir.is_empty() {
                        file.to_string()
                    } else {
                        format!("{dir}/{file}")
                    }
                }),
                retired: build_rule.retired,
            });
            let outcome =
                RatchetOutcome::from((&ratchet, root.as_path(), &BTreeSet::from(&scanner)));
            assert!(
                outcome.violations.is_empty(),
                "forbid_build_script_cfgs violation: {outcome:?}"
            );
        }
    }
}

#[test]
fn forbid_deps_enforces_layer_and_glob_denials() {
    let repo = FixtureRepo::new();
    repo.write(
        "crates/core/acme_core/Cargo.toml",
        r#"
[package]
name = "acme_core"
version = "0.1.0"
edition = "2024"
"#,
    );
    repo.write(
        "crates/product/acme_feature/Cargo.toml",
        r#"
[package]
name = "acme_feature"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_core = { path = "../../core/acme_core" }
"#,
    );
    repo.write(
        "architecture.ron",
        r#"
(
    layers: (
        sdk: ["crates/core/*"],
        features: ["crates/product/*"],
    ),
    baselines_dir: ".arch",
    forbid_deps: [
        (
            rule_id: "core_no_product_deps",
            from_layer: Some(Sdk),
            deny_globs: ["crates/product/**"],
            retired: true,
        ),
    ],
)
"#,
    );

    let clean = AuditReport::try_from(repo.root()).expect("clean audit");
    assert!(bool::from(&clean), "{}", clean);

    repo.write(
        "crates/core/acme_core/Cargo.toml",
        r#"
[package]
name = "acme_core"
version = "0.1.0"
edition = "2024"

[dependencies]
acme_feature = { path = "../../product/acme_feature" }
"#,
    );
    let broken = AuditReport::try_from(repo.root()).expect("broken audit");
    assert!(!bool::from(&broken));
    let violations = Vec::<&RatchetViolation>::from(&broken);
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].kind, RatchetViolationKind::RetiredNotEmpty);
    assert_eq!(
        violations[0].key,
        "crates/core/acme_core/Cargo.toml|acme_core|acme_feature"
    );
}

#[test]
fn forbid_cfg_features_manifest_scanner_and_shrink_only_ratchet() {
    let repo = FixtureRepo::new();
    repo.write(
        "crates/core/acme_legacy/Cargo.toml",
        r#"
[package]
name = "acme_legacy"
version = "0.1.0"
edition = "2024"

[features]
enterprise = []
"#,
    );
    repo.write(
        "crates/core/acme_clean/Cargo.toml",
        r#"
[package]
name = "acme_clean"
version = "0.1.0"
edition = "2024"

[features]
standard = []
"#,
    );
    repo.write(
        ".arch/cfg_manifests.baseline",
        "crates/core/acme_legacy/Cargo.toml\n",
    );
    repo.write(
        "architecture.ron",
        r#"
(
    layers: (sdk: ["crates/core/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        ForbidCfgFeatures((
            rule_id: "core_no_enterprise_manifests",
            crate_globs: ["crates/core/*"],
            forbid_features: ["enterprise"],
            check_manifests: true,
            check_sources: false,
            baseline: Some("cfg_manifests.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );
    repo.init_git_with_base_commit();

    let baseline_ok =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify baseline");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    repo.write(
        "crates/core/acme_clean/Cargo.toml",
        r#"
[package]
name = "acme_clean"
version = "0.1.0"
edition = "2024"

[features]
forwarded = ["acme_legacy/enterprise"]
"#,
    );
    let new_violation =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify new violation");
    assert!(!bool::from(&new_violation));
    assert_eq!(Vec::<&RatchetViolation>::from(&new_violation).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&new_violation)[0].kind,
        RatchetViolationKind::NewViolation
    );

    repo.write(
        ".arch/cfg_manifests.baseline",
        "crates/core/acme_clean/Cargo.toml\ncrates/core/acme_legacy/Cargo.toml\n",
    );
    let baseline_growth =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify baseline growth");
    assert!(!bool::from(&baseline_growth));
    assert_eq!(Vec::<&RatchetViolation>::from(&baseline_growth).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&baseline_growth)[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
}

#[cfg(feature = "ci-syntax")]
#[test]
fn forbid_cfg_features_source_scanner_and_shrink_only_ratchet() {
    let repo = FixtureRepo::new();
    repo.write(
        "crates/core/acme_api/src/lib.rs",
        r#"
#[cfg(feature = "enterprise")]
pub fn legacy_gate() {}

#[cfg(test)]
mod tests {
    #[cfg(feature = "enterprise")]
    fn ignored_in_tests() {}
}
"#,
    );
    repo.write(
        ".arch/cfg_sources.baseline",
        "crates/core/acme_api/src/lib.rs|1\n",
    );
    repo.write(
        "architecture.ron",
        r#"
(
    layers: (sdk: ["crates/core/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        ForbidCfgFeatures((
            rule_id: "core_no_enterprise_sources",
            crate_globs: ["crates/core/*"],
            forbid_features: ["enterprise"],
            check_manifests: false,
            check_sources: true,
            baseline: Some("cfg_sources.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );
    repo.init_git_with_base_commit();

    let baseline_ok =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify baseline");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    repo.write(
        "crates/core/acme_api/src/lib.rs",
        r#"
#[cfg(feature = "enterprise")]
pub fn legacy_gate() {}

pub fn sneaky() -> bool {
    cfg!(feature = "enterprise")
}
"#,
    );
    let regression =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify regression");
    assert!(!bool::from(&regression));
    assert_eq!(Vec::<&RatchetViolation>::from(&regression).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regression)[0].kind,
        RatchetViolationKind::NewViolation
    );

    repo.write(
        ".arch/cfg_sources.baseline",
        "crates/core/acme_api/src/lib.rs|2\n",
    );
    let growth =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify growth");
    assert!(!bool::from(&growth));
    assert_eq!(Vec::<&RatchetViolation>::from(&growth).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&growth)[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
}

#[test]
fn forbid_build_script_cfgs_rejects_rustc_cfg_and_cfg_aliases_and_ratchet_growth() {
    let repo = FixtureRepo::new();
    repo.write(
        "crates/core/acme_legacy/build.rs",
        r#"
fn main() {
    println!("cargo::rustc-cfg=host");
}
"#,
    );
    repo.write(
        "crates/core/acme_clean/build.rs",
        r#"
fn main() {
    println!("cargo::rustc-cfg=native_host");
    println!("cargo::rustc-cfg=ui_kit");
    cfg_aliases::cfg_aliases! {
        unix_like: { unix },
    }
}
"#,
    );
    repo.write(
        ".arch/build_cfgs.baseline",
        "crates/core/acme_legacy/build.rs\n",
    );
    repo.write(
        "architecture.ron",
        r#"
(
    layers: (sdk: ["crates/core/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        ForbidBuildScriptCfgs((
            rule_id: "no_custom_host_ui_cfgs",
            crate_globs: ["crates/core/*"],
            forbid_cfgs: ["host", "ui"],
            baseline: Some("build_cfgs.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );
    repo.init_git_with_base_commit();

    let baseline_ok =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify baseline");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    repo.write(
        "crates/core/acme_clean/build.rs",
        r#"
fn main() {
    cfg_aliases::cfg_aliases! {
        ui: { any(target_os = "macos", target_os = "ios") },
    }
}
"#,
    );
    let regression =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify regression");
    assert!(!bool::from(&regression));
    assert_eq!(Vec::<&RatchetViolation>::from(&regression).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regression)[0].kind,
        RatchetViolationKind::NewViolation
    );
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regression)[0].key,
        "crates/core/acme_clean/build.rs"
    );

    repo.write(
        ".arch/build_cfgs.baseline",
        "crates/core/acme_clean/build.rs\ncrates/core/acme_legacy/build.rs\n",
    );
    let growth =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify growth");
    assert!(!bool::from(&growth));
    assert_eq!(Vec::<&RatchetViolation>::from(&growth).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&growth)[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
}

#[cfg(feature = "ci-syntax")]
#[test]
fn cross_crate_system_sets_rejects_sibling_references_and_ratchet_growth() {
    let repo = FixtureRepo::new();
    repo.write(
        "crates/modules/acme_layout/Cargo.toml",
        r#"
[package]
name = "acme_layout"
version = "0.1.0"
edition = "2024"
"#,
    );
    repo.write(
        "crates/modules/acme_layout/src/lib.rs",
        r#"
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayoutSyncSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutPhaseSet {
    Prepare,
    Present,
}
"#,
    );
    repo.write(
        "crates/modules/acme_browser/Cargo.toml",
        r#"
[package]
name = "acme_browser"
version = "0.1.0"
edition = "2024"
"#,
    );
    repo.write(
        "crates/modules/acme_browser/src/lib.rs",
        r#"
use acme_layout::LayoutSyncSet;

pub fn register() {
    let _ = LayoutSyncSet;
}
"#,
    );
    repo.write(
        ".arch/system_sets.baseline",
        "crates/modules/acme_browser/src/lib.rs -> acme_layout::LayoutSyncSet\n",
    );
    repo.write(
        "architecture.ron",
        r#"
(
    layers: (features: ["crates/modules/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        CrossCrateSystemSets((
            rule_id: "sibling_system_sets",
            crate_globs: ["crates/modules/*"],
            baseline: Some("system_sets.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );
    repo.init_git_with_base_commit();

    let baseline_ok =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify baseline");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    repo.write(
        "crates/modules/acme_browser/src/present.rs",
        r#"
pub fn draw() {
    let _ = acme_layout::LayoutPhaseSet::Present;
}
"#,
    );
    let regression =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify regression");
    assert!(!bool::from(&regression));
    assert_eq!(Vec::<&RatchetViolation>::from(&regression).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regression)[0].kind,
        RatchetViolationKind::NewViolation
    );
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regression)[0].key,
        "crates/modules/acme_browser/src/present.rs -> acme_layout::LayoutPhaseSet"
    );

    repo.write(
        ".arch/system_sets.baseline",
        "crates/modules/acme_browser/src/lib.rs -> acme_layout::LayoutSyncSet\n\
         crates/modules/acme_browser/src/present.rs -> acme_layout::LayoutPhaseSet\n",
    );
    let growth =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify growth");
    assert!(!bool::from(&growth));
    assert_eq!(Vec::<&RatchetViolation>::from(&growth).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&growth)[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
}

#[cfg(feature = "ci-syntax")]
#[test]
fn entity_relationships_and_resource_hygiene_reject_regressions_and_baseline_growth() {
    let repo = FixtureRepo::new();
    repo.write(
        "crates/modules/acme_party/src/lib.rs",
        r#"
#[derive(Component)]
pub struct LegacyPartyLink {
    pub party_id: PartyId,
}

#[derive(Component, Serialize, Deserialize)]
pub struct PartyDto {
    pub party_id: String,
}

#[derive(Resource, Default)]
pub struct AllowedEntityIndex {
    pub slots: EntityHashSet,
}

#[derive(Resource, Default)]
pub struct LegacyEntityMap {
    pub names: HashMap<Entity, String>,
}
"#,
    );
    repo.write(
        ".arch/entity_relationships.baseline",
        "crates/modules/acme_party/src/lib.rs|LegacyPartyLink|party_id\n",
    );
    repo.write(
        ".arch/resource_hygiene.baseline",
        "crates/modules/acme_party/src/lib.rs|LegacyEntityMap\n",
    );
    repo.write(
        "architecture.ron",
        r#"
(
    layers: (features: ["crates/modules/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        EntityRelationships((
            rule_id: "no_party_fk",
            layers: [Features],
            forbidden_field_names: ["party_id"],
            forbidden_type_names: ["String", "PartyId"],
            baseline: Some("entity_relationships.baseline"),
            retired: false,
        )),
        ResourceHygiene((
            rule_id: "no_entity_resources",
            layers: [Features],
            allowlist: ["crates/modules/acme_party/src/lib.rs|AllowedEntityIndex"],
            baseline: Some("resource_hygiene.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );
    repo.init_git_with_base_commit();

    let baseline_ok =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify baseline");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    repo.write(
        "crates/modules/acme_party/src/extra.rs",
        r#"
#[derive(Component)]
pub struct SneakyLink {
    pub party_id: String,
}

#[derive(Resource)]
pub struct SneakyCache(BTreeSet<Entity>);
"#,
    );
    let regression =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify regression");
    assert!(!bool::from(&regression));
    assert_eq!(Vec::<&RatchetViolation>::from(&regression).len(), 2);
    assert!(
        Vec::<&RatchetViolation>::from(&regression)
            .iter()
            .all(|v| v.kind == RatchetViolationKind::NewViolation)
    );

    repo.write(
        ".arch/entity_relationships.baseline",
        "crates/modules/acme_party/src/extra.rs|SneakyLink|party_id\n\
         crates/modules/acme_party/src/lib.rs|LegacyPartyLink|party_id\n",
    );
    repo.write(
        ".arch/resource_hygiene.baseline",
        "crates/modules/acme_party/src/extra.rs|SneakyCache\n\
         crates/modules/acme_party/src/lib.rs|LegacyEntityMap\n",
    );
    let growth =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify growth");
    assert!(!bool::from(&growth));
    assert_eq!(Vec::<&RatchetViolation>::from(&growth).len(), 2);
    assert!(
        Vec::<&RatchetViolation>::from(&growth)
            .iter()
            .all(|v| v.kind == RatchetViolationKind::BaselineGrowth)
    );
}

#[test]
fn forbid_inventory_manifest_ratchet_rejects_new_dep_and_baseline_growth() {
    let repo = FixtureRepo::new();
    repo.write(
        "crates/modules/acme_legacy/Cargo.toml",
        r#"
[package]
name = "acme_legacy"
version = "0.1.0"
edition = "2024"

[dependencies]
inventory = "0.3"
"#,
    );
    repo.write(
        "crates/modules/acme_clean/Cargo.toml",
        r#"
[package]
name = "acme_clean"
version = "0.1.0"
edition = "2024"
"#,
    );
    repo.write(
        ".arch/inventory_manifests.baseline",
        "crates/modules/acme_legacy/Cargo.toml\n",
    );
    repo.write(
        "architecture.ron",
        r#"
(
    layers: (features: ["crates/modules/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        ForbidInventory((
            rule_id: "no_inventory_manifests",
            layers: [Features],
            check_manifests: true,
            check_sources: false,
            baseline: Some("inventory_manifests.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );
    repo.init_git_with_base_commit();

    let baseline_ok =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify baseline");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    repo.write(
        "crates/modules/acme_clean/Cargo.toml",
        r#"
[package]
name = "acme_clean"
version = "0.1.0"
edition = "2024"

[target.'cfg(unix)'.dependencies]
reg = { package = "inventory", version = "0.3" }
"#,
    );
    let regression =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify regression");
    assert!(!bool::from(&regression));
    assert_eq!(Vec::<&RatchetViolation>::from(&regression).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regression)[0].kind,
        RatchetViolationKind::NewViolation
    );
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regression)[0].key,
        "crates/modules/acme_clean/Cargo.toml"
    );

    repo.write(
        ".arch/inventory_manifests.baseline",
        "crates/modules/acme_clean/Cargo.toml\ncrates/modules/acme_legacy/Cargo.toml\n",
    );
    let growth =
        AuditReport::try_from(&WorkspaceAuditor::try_from((repo.root(), "main")).expect("load"))
            .expect("verify growth");
    assert!(!bool::from(&growth));
    assert_eq!(Vec::<&RatchetViolation>::from(&growth).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&growth)[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
}
