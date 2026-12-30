use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::str::FromStr;

use ron::ser::{PrettyConfig, to_string_pretty};
use tempfile::TempDir;

use super::{
    ArchitectureRule, ArchitectureSpec, AuditReport, BaselineCounts, BaselineSet,
    CrossCrateSystemSetsRule, EntityRelationshipRule, ForbidBuildScriptCfgsRule,
    ForbidCfgFeaturesRule, ForbidDepsRule, ForbidInventoryRule, LayerKind, LayerSpec, Ratchet,
    RatchetConfig, RatchetOutcome, RatchetViolation, RatchetViolationKind, ResourceHygieneRule,
    RuleSpec,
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
            ArchitectureRule::EntityRelationships(EntityRelationshipRule {
                rule_id: "components_no_fk".into(),
                crate_globs: vec!["crates/modules/*".into()],
                layers: vec![LayerKind::Features],
                exclude_globs: Vec::new(),
                forbidden_field_names: vec!["team_id".into()],
                forbidden_field_suffixes: vec!["_id".into()],
                forbidden_type_names: vec!["String".into(), "Uuid".into(), "TeamId".into()],
                exempt_derives: vec!["Serialize".into(), "Deserialize".into()],
                baseline: None,
                retired: true,
            }),
            ArchitectureRule::ResourceHygiene(ResourceHygieneRule {
                rule_id: "resources_no_entity_maps".into(),
                crate_globs: vec!["crates/**".into()],
                layers: Vec::new(),
                exclude_globs: Vec::new(),
                allowlist: vec!["crates/core/src/index.rs|CachedIndex".into()],
                baseline: Some("resource_hygiene.baseline".into()),
                retired: false,
            }),
            ArchitectureRule::ForbidInventory(ForbidInventoryRule {
                rule_id: "no_inventory".into(),
                crate_globs: vec!["crates/**".into()],
                layers: Vec::new(),
                exclude_globs: Vec::new(),
                check_manifests: true,
                check_sources: true,
                baseline: Some("inventory.baseline".into()),
                retired: false,
            }),
        ],
    };
    let encoded = to_string_pretty(&spec, PrettyConfig::default()).expect("serialize spec");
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
    let ratchet = Ratchet::from(RatchetConfig {
        rule_id: "sample_rule".into(),
        baseline_rel_path: None,
        retired: false,
    });

    let shrunk_current = BTreeSet::from(["a|x".to_string()]);
    let shrunk_outcome =
        RatchetOutcome::from((&ratchet, &shrunk_current, Some(&baseline.entries), None));
    assert!(shrunk_outcome.violations.is_empty(), "{shrunk_outcome:?}");
    assert_eq!(shrunk_outcome.current_count, 1);
    assert_eq!(shrunk_outcome.baseline_count, 2);

    let new_violation_current = BTreeSet::from(["a|x".to_string(), "c|z".to_string()]);
    let new_outcome = RatchetOutcome::from((
        &ratchet,
        &new_violation_current,
        Some(&baseline.entries),
        None,
    ));
    assert!(!new_outcome.violations.is_empty());
    assert_eq!(new_outcome.violations.len(), 1);
    assert_eq!(
        new_outcome.violations[0].kind,
        RatchetViolationKind::NewViolation
    );
    assert_eq!(new_outcome.violations[0].key, "c|z");

    let grown_baseline = BaselineSet::from_str("a|x\nb|y\nc|z\n").expect("grown baseline");
    let growth_outcome = RatchetOutcome::from((
        &ratchet,
        &new_violation_current,
        Some(&grown_baseline.entries),
        Some(&baseline.entries),
    ));
    assert!(!growth_outcome.violations.is_empty());
    assert_eq!(growth_outcome.violations.len(), 1);
    assert_eq!(
        growth_outcome.violations[0].kind,
        RatchetViolationKind::BaselineGrowth
    );
    assert_eq!(growth_outcome.violations[0].key, "c|z");

    let retired = Ratchet::from(RatchetConfig {
        rule_id: "retired_rule".into(),
        baseline_rel_path: None,
        retired: true,
    });
    assert!(
        RatchetOutcome::from((&retired, &BTreeSet::new(), None, None))
            .violations
            .is_empty()
    );
    let retired_with_debt =
        RatchetOutcome::from((&retired, &shrunk_current, Some(&baseline.entries), None));
    assert!(!retired_with_debt.violations.is_empty());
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
    assert_eq!(parsed.entries.len(), 2);
}

#[test]
fn baseline_counts_enforces_strict_ordering_and_shrink_only_counts() {
    let base = BaselineCounts::from_str("crates/a/src/lib.rs|3\ncrates/b/Cargo.toml\n")
        .expect("valid counted baseline");
    assert_eq!(base.entries.get("crates/a/src/lib.rs"), Some(&3));
    assert_eq!(base.entries.get("crates/b/Cargo.toml"), Some(&1));

    assert!(BaselineCounts::from_str("crates/b.rs|1\ncrates/a.rs|1\n").is_err());
    assert!(BaselineCounts::from_str("crates/a.rs|1\ncrates/a.rs|1\n").is_err());
    assert!(BaselineCounts::from_str("crates/a.rs|0\n").is_err());
    assert!(BaselineCounts::from_str("crates/a.rs|abc\n").is_err());

    let ratchet = Ratchet::from(RatchetConfig {
        rule_id: "counted_rule".into(),
        baseline_rel_path: None,
        retired: false,
    });
    let shrunk = BTreeMap::from([("crates/a/src/lib.rs".to_string(), 2usize)]);
    assert!(
        RatchetOutcome::from((
            ratchet.config.rule_id.as_str(),
            ratchet.config.retired,
            &shrunk,
            Some(&base.entries),
            Some(&base.entries),
        ))
        .violations
        .is_empty()
    );

    let grown_baseline =
        BaselineCounts::from_str("crates/a/src/lib.rs|4\ncrates/b/Cargo.toml\n").expect("grown");
    let growth = RatchetOutcome::from((
        ratchet.config.rule_id.as_str(),
        ratchet.config.retired,
        &shrunk,
        Some(&grown_baseline.entries),
        Some(&base.entries),
    ));
    assert!(!growth.violations.is_empty());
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

    let initial = AuditReport::try_from(workspace.root()).expect("audit initial");
    assert!(bool::from(&initial), "{}", initial);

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
    let with_new_dep = AuditReport::try_from(workspace.root()).expect("audit new dep");
    assert!(!bool::from(&with_new_dep));
    let violations = Vec::<&RatchetViolation>::from(&with_new_dep);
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
    let after_deleting_debt = AuditReport::try_from(workspace.root()).expect("audit deleted debt");
    assert!(bool::from(&after_deleting_debt), "{}", after_deleting_debt);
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

    let baseline_ok = AuditReport::try_from(workspace.root()).expect("audit baseline");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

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
    let regression = AuditReport::try_from(workspace.root()).expect("audit regression");
    assert!(!bool::from(&regression));
    let violations = Vec::<&RatchetViolation>::from(&regression);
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

    let ok_report = AuditReport::try_from(workspace.root()).expect("baseline ok");
    assert!(bool::from(&ok_report), "{}", ok_report);

    workspace.write(
        "crates/core/acme_core/src/extra.rs",
        r#"
#[cfg_attr(feature = "proprietary", allow(dead_code))]
pub fn extra() {}
"#,
    );
    let regressed = AuditReport::try_from(workspace.root()).expect("regressed");
    assert!(!bool::from(&regressed));
    assert_eq!(Vec::<&RatchetViolation>::from(&regressed).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regressed)[0].key,
        "crates/core/acme_core/src/extra.rs"
    );
}

#[test]
fn synthetic_bevy_workspace_enforces_entity_relationships_defaults_and_ratchet() {
    let workspace = SyntheticWorkspace::new();
    workspace.write(
        "crates/modules/acme_guild/src/lib.rs",
        r#"
#[derive(Component)]
#[relationship(relationship_target = GuildMembers)]
pub struct InGuild(pub Entity);

#[derive(Component)]
pub struct LinkedMember {
    pub guild_id: Entity,
    pub slot_id: u64,
}

#[derive(Component, Serialize, Deserialize)]
pub struct PersistedGuildDto {
    pub guild_id: String,
    pub owner_id: uuid::Uuid,
}

#[derive(Component)]
pub struct LegacyGuildMember {
    pub guild_id: String,
}

#[cfg(test)]
#[derive(Component)]
struct TestOnlyForeignKey {
    guild_id: String,
}
"#,
    );
    workspace.write(
        ".arch/entity_fk.baseline",
        "crates/modules/acme_guild/src/lib.rs|LegacyGuildMember|guild_id\n",
    );
    workspace.write(
        "architecture.ron",
        r#"
(
    layers: (features: ["crates/modules/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        EntityRelationships((
            rule_id: "components_no_foreign_keys",
            layers: [Features],
            baseline: Some("entity_fk.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );

    let baseline_ok = AuditReport::try_from(workspace.root()).expect("baseline ok");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    workspace.write(
        "crates/modules/acme_guild/src/quest.rs",
        r#"
#[derive(bevy_ecs::prelude::Component)]
pub struct ActiveQuest {
    pub quest_id: Option<uuid::Uuid>,
}
"#,
    );
    let regressed = AuditReport::try_from(workspace.root()).expect("regressed");
    assert!(!bool::from(&regressed));
    assert_eq!(Vec::<&RatchetViolation>::from(&regressed).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regressed)[0].kind,
        RatchetViolationKind::NewViolation
    );
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regressed)[0].key,
        "crates/modules/acme_guild/src/quest.rs|ActiveQuest|quest_id"
    );

    workspace.write(
        "crates/modules/acme_guild/src/quest.rs",
        "#[derive(Component)]\npub struct ActiveQuest { pub quest: Entity }\n",
    );
    workspace.write(
        "crates/modules/acme_guild/src/lib.rs",
        "#[derive(Component)]\npub struct GuildMember { pub guild: Entity }\n",
    );
    workspace.write(
        "architecture.ron",
        r#"
(
    layers: (features: ["crates/modules/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        EntityRelationships((
            rule_id: "components_no_foreign_keys",
            layers: [Features],
            retired: true,
        )),
    ],
)
"#,
    );
    let retired_ok = AuditReport::try_from(workspace.root()).expect("retired ok");
    assert!(bool::from(&retired_ok), "{}", retired_ok);
}

#[test]
fn synthetic_bevy_workspace_enforces_resource_hygiene_allowlist_and_ratchet() {
    let workspace = SyntheticWorkspace::new();
    workspace.write(
        "crates/core/acme_world/src/lib.rs",
        r#"
#[derive(Resource, Default)]
pub struct AllowedIndex {
    pub nodes: EntityHashMap<u32>,
}

#[derive(Resource, Default)]
pub struct LegacyTracker {
    pub by_entity: std::collections::BTreeMap<(Entity, u32), String>,
}

#[derive(Resource, Default)]
pub struct NameLookup {
    pub by_name: HashMap<String, Entity>,
}

#[derive(Component, Default)]
pub struct ComponentSideTable {
    pub rows: HashMap<Entity, u32>,
}

#[cfg(test)]
#[derive(Resource, Default)]
struct TestOnlyEntitySet(BTreeSet<Entity>);
"#,
    );
    workspace.write(
        ".arch/resource_hygiene.baseline",
        "crates/core/acme_world/src/lib.rs|LegacyTracker\n",
    );
    workspace.write(
        "architecture.ron",
        r#"
(
    layers: (sdk: ["crates/core/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        ResourceHygiene((
            rule_id: "no_entity_keyed_resources",
            crate_globs: ["crates/**"],
            allowlist: ["crates/core/acme_world/src/lib.rs|AllowedIndex"],
            baseline: Some("resource_hygiene.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );

    let baseline_ok = AuditReport::try_from(workspace.root()).expect("baseline ok");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    workspace.write(
        "crates/core/acme_world/src/extra.rs",
        r#"
#[derive(bevy_ecs::prelude::Resource)]
pub struct BadSet(Option<HashSet<Entity>>);
"#,
    );
    let regressed = AuditReport::try_from(workspace.root()).expect("regressed");
    assert!(!bool::from(&regressed));
    assert_eq!(Vec::<&RatchetViolation>::from(&regressed).len(), 1);
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regressed)[0].kind,
        RatchetViolationKind::NewViolation
    );
    assert_eq!(
        Vec::<&RatchetViolation>::from(&regressed)[0].key,
        "crates/core/acme_world/src/extra.rs|BadSet"
    );
}

#[test]
fn synthetic_bevy_workspace_enforces_forbid_inventory_manifests_and_sources() {
    let workspace = SyntheticWorkspace::new();
    workspace.write(
        "crates/modules/acme_legacy/Cargo.toml",
        r#"
[package]
name = "acme_legacy"
version = "0.1.0"
edition = "2024"

[dependencies]
link_reg = { package = "inventory", version = "0.3" }
"#,
    );
    workspace.write(
        "crates/modules/acme_legacy/src/lib.rs",
        r#"
use acme_core::__private::inventory as link_reg;

inventory::collect!(PluginEntry);
link_reg::submit! { PluginEntry }

pub fn load() {
    for _ in inventory::iter::<PluginEntry> {}
}

pub fn expand() {
    let _ = quote::quote! {
        ::acme_core::__private::inventory::submit! { PluginEntry }
    };
}

#[cfg(test)]
mod tests {
    inventory::submit! { PluginEntry }
}
"#,
    );
    workspace.write(
        "crates/modules/acme_clean/Cargo.toml",
        r#"
[package]
name = "acme_clean"
version = "0.1.0"
edition = "2024"
"#,
    );
    workspace.write(
        "crates/modules/acme_clean/src/lib.rs",
        r#"
use crate::inventory::Bag;

pub fn inspect() {
    let _ = Bag::default();
    let _ = crate::inventory::iter();
}
"#,
    );
    workspace.write(
        ".arch/inventory.baseline",
        "crates/modules/acme_legacy/Cargo.toml\n\
         crates/modules/acme_legacy/src/lib.rs::collect|1\n\
         crates/modules/acme_legacy/src/lib.rs::iter|1\n\
         crates/modules/acme_legacy/src/lib.rs::submit|2\n",
    );
    workspace.write(
        "architecture.ron",
        r#"
(
    layers: (features: ["crates/modules/*"]),
    baselines_dir: ".arch",
    architecture_rules: [
        ForbidInventory((
            rule_id: "no_link_time_inventory",
            layers: [Features],
            baseline: Some("inventory.baseline"),
            retired: false,
        )),
    ],
)
"#,
    );

    let baseline_ok = AuditReport::try_from(workspace.root()).expect("baseline ok");
    assert!(bool::from(&baseline_ok), "{}", baseline_ok);

    workspace.write(
        "crates/modules/acme_clean/Cargo.toml",
        r#"
[package]
name = "acme_clean"
version = "0.1.0"
edition = "2024"

[dependencies]
inventory = "0.3"
"#,
    );
    workspace.write(
        "crates/modules/acme_clean/src/lib.rs",
        r#"
use inventory::submit;

submit! { PluginEntry }
"#,
    );
    let regressed = AuditReport::try_from(workspace.root()).expect("regressed");
    assert!(!bool::from(&regressed));
    let keys: BTreeSet<&str> = Vec::<&RatchetViolation>::from(&regressed)
        .into_iter()
        .map(|violation| violation.key.as_str())
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "crates/modules/acme_clean/Cargo.toml",
            "crates/modules/acme_clean/src/lib.rs::submit",
        ])
    );
}
