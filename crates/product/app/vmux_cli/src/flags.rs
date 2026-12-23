use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::{Deserialize, Serialize};
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_feature::ManifestFlagDefinition;
use vmux_feature::flag::Declaration;
use vmux_feature::manifest::{FeatureManifest, ManifestLocation};
use vmux_flag::{
    ENV_VAR, FlagDefinition, FlagEnvOverrides, FlagKind, FlagLocalOverrides, FlagSource, FlagValue,
};
use vmux_path::{AtomicFile, BoundedFile};
use vmux_profile::{Profile, ProfilePaths};

const MAX_FLAG_FILE_BYTES: u64 = 1024 * 1024;

pub(crate) struct FlagsCliPlugin;

impl Plugin for FlagsCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (list, set));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct StoredFlagOverrides {
    #[serde(default)]
    overrides: BTreeMap<String, FlagValue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FlagCatalogRow {
    key: String,
    kind: String,
    default: FlagValue,
    value: FlagValue,
    override_value: Option<FlagValue>,
    enabled: bool,
    source: String,
    owner: String,
    description: String,
    requires: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct FlagCatalogSnapshot {
    rows: Vec<FlagCatalogRow>,
}

impl
    From<(
        &BTreeMap<String, FlagDefinition>,
        &FlagLocalOverrides,
        &FlagEnvOverrides,
    )> for FlagCatalogSnapshot
{
    fn from(
        (declarations, local, env): (
            &BTreeMap<String, FlagDefinition>,
            &FlagLocalOverrides,
            &FlagEnvOverrides,
        ),
    ) -> Self {
        let keys: BTreeSet<&str> = declarations
            .keys()
            .chain(local.0.keys())
            .chain(env.0.keys())
            .map(String::as_str)
            .collect();
        let mut raw_enabled = BTreeMap::new();
        let mut raw_entries = BTreeMap::new();
        for key in &keys {
            let def = declarations.get(*key);
            let default = def
                .map(|d| d.default.clone())
                .unwrap_or(FlagValue::Bool(false));
            let (value, override_value, source) = if let Some(val) = env.0.get(*key) {
                (val.clone(), Some(val.clone()), FlagSource::Env)
            } else if let Some(val) = local.0.get(*key) {
                (val.clone(), Some(val.clone()), FlagSource::Local)
            } else {
                (default.clone(), None, FlagSource::Default)
            };
            raw_enabled.insert(*key, bool::from(&value));
            raw_entries.insert(*key, (def, default, value, override_value, source));
        }
        let mut rows = Vec::with_capacity(keys.len());
        for key in keys {
            let (def, default, value, override_value, source) = raw_entries.remove(key).unwrap();
            let mut enabled = *raw_enabled.get(key).unwrap_or(&false);
            if enabled && let Some(definition) = def {
                let mut stack: Vec<&str> = definition.requires.iter().map(String::as_str).collect();
                let mut visited = BTreeSet::from([key]);
                while let Some(dep) = stack.pop() {
                    if !raw_enabled.get(dep).copied().unwrap_or(false) {
                        enabled = false;
                        break;
                    }
                    if visited.insert(dep)
                        && let Some(dep_def) = declarations.get(dep)
                    {
                        stack.extend(dep_def.requires.iter().map(String::as_str));
                    }
                }
            }
            let kind = match def.map(|d| d.kind).unwrap_or(FlagKind::Dev) {
                FlagKind::KillSwitch => "kill_switch",
                FlagKind::Release => "release",
                FlagKind::Experiment => "experiment",
                FlagKind::Dev => "dev",
            };
            let source_label = match source {
                FlagSource::Default => "default",
                FlagSource::Cloud => "cloud",
                FlagSource::Local => "local",
                FlagSource::Env => "env",
            };
            rows.push(FlagCatalogRow {
                key: key.to_string(),
                kind: kind.to_string(),
                default,
                value,
                override_value,
                enabled,
                source: source_label.to_string(),
                owner: def.map(|d| d.owner.clone()).unwrap_or_default(),
                description: def.map(|d| d.description.clone()).unwrap_or_default(),
                requires: def.map(|d| d.requires.clone()).unwrap_or_default(),
            });
        }
        Self { rows }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FlagSetOutput {
    key: String,
    action: String,
    value: FlagValue,
    override_value: Option<FlagValue>,
    enabled: bool,
    source: String,
    path: String,
}

#[derive(SystemParam)]
struct FlagCatalog<'w, 's> {
    manifests: Query<'w, 's, &'static FeatureManifest>,
}

impl FlagCatalog<'_, '_> {
    fn declarations(
        &self,
        root_override: Option<&str>,
    ) -> Result<BTreeMap<String, FlagDefinition>, String> {
        let mut flags = BTreeMap::new();
        for manifest in &self.manifests {
            for declaration in &manifest.flags {
                let definition = ManifestFlagDefinition::from(declaration).0;
                flags.insert(definition.key.0.clone(), definition);
            }
        }
        let workspace = root_override.map(PathBuf::from).or_else(|| {
            std::env::current_dir().ok().and_then(|dir| {
                dir.ancestors()
                    .find(|path| path.join("Cargo.toml").is_file() && path.join("crates").is_dir())
                    .map(Path::to_path_buf)
            })
        });
        if let Some(root) = workspace {
            for group in ["product/feature", "product", "product/app", "sdk"] {
                let Ok(entries) = std::fs::read_dir(root.join("crates").join(group)) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let crate_dir = entry.path();
                    if !crate_dir.is_dir() {
                        continue;
                    }
                    let Ok(ManifestLocation(Some(manifest_path))) =
                        ManifestLocation::try_from(crate_dir.as_path())
                    else {
                        continue;
                    };
                    let source =
                        BoundedFile::read_regular_to_string(&manifest_path, MAX_FLAG_FILE_BYTES)
                            .map_err(|error| {
                                format!("cannot read {}: {error}", manifest_path.display())
                            })?;
                    let manifest = FeatureManifest::try_parse(&source).map_err(|error| {
                        format!("invalid manifest {}: {error}", manifest_path.display())
                    })?;
                    for declaration in &manifest.flags {
                        let definition = ManifestFlagDefinition::from(declaration).0;
                        flags.entry(definition.key.0.clone()).or_insert(definition);
                    }
                }
            }
        }
        Ok(flags)
    }

    fn load_overrides(
        profile: Option<&str>,
    ) -> Result<(PathBuf, FlagLocalOverrides, FlagEnvOverrides), String> {
        let paths = match profile {
            Some(name) => ProfilePaths::for_profile(Profile::named(name)),
            None => ProfilePaths::current(),
        };
        let path = paths.storage().flag_overrides();
        let local = match BoundedFile::read_optional_regular_to_string(&path, MAX_FLAG_FILE_BYTES)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?
        {
            Some(content) => {
                let stored: StoredFlagOverrides = ron::from_str(&content)
                    .map_err(|error| format!("invalid {}: {error}", path.display()))?;
                FlagLocalOverrides(stored.overrides)
            }
            None => FlagLocalOverrides::default(),
        };
        let env = match std::env::var(ENV_VAR) {
            Ok(raw) if !raw.trim().is_empty() => FlagEnvOverrides::try_from(raw.as_str())
                .map_err(|error| format!("invalid {ENV_VAR}: {error}"))?,
            _ => FlagEnvOverrides::default(),
        };
        Ok((path, local, env))
    }
}

fn list(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    catalog: FlagCatalog,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "flags.list" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let outcome = (|| -> Result<u8, String> {
            let declarations = catalog.declarations(value("root"))?;
            let (_, local, env) = FlagCatalog::load_overrides(value("profile"))?;
            let rows = FlagCatalogSnapshot::from((&declarations, &local, &env)).rows;
            if vmux_ecs::cli::CliFlag::from((invocation, "json")).0 {
                let rendered = serde_json::to_string_pretty(&rows)
                    .map_err(|error| format!("cannot serialize flag catalog: {error}"))?;
                println!("{rendered}");
            } else if rows.is_empty() {
                println!("No feature flags declared.");
            } else {
                println!(
                    "{:<24} {:<12} {:<8} {:<8} {:<8} {:<14} DESCRIPTION",
                    "KEY", "KIND", "DEFAULT", "VALUE", "SOURCE", "OWNER"
                );
                for row in &rows {
                    let owner = if row.owner.is_empty() {
                        "-"
                    } else {
                        row.owner.as_str()
                    };
                    let description = if row.description.is_empty() {
                        "-"
                    } else {
                        row.description.as_str()
                    };
                    println!(
                        "{:<24} {:<12} {:<8} {:<8} {:<8} {:<14} {}",
                        row.key, row.kind, row.default, row.value, row.source, owner, description
                    );
                }
            }
            Ok(0)
        })();
        commands.entity(entity).insert(CliResult(outcome));
    }
}

fn set(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    catalog: FlagCatalog,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "flags.set" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let outcome = (|| -> Result<u8, String> {
            let key = value("key").ok_or_else(|| "missing feature flag key".to_string())?;
            if !Declaration::is_valid_key(key) {
                return Err(format!("invalid feature flag key `{key}`"));
            }
            let action = value("value").ok_or_else(|| {
                "missing feature flag value (expected on, off, or reset)".to_string()
            })?;
            let declarations = catalog.declarations(value("root"))?;
            let (path, mut local, env) = FlagCatalog::load_overrides(value("profile"))?;
            if !declarations.is_empty()
                && !declarations.contains_key(key)
                && !(action == "reset" && local.0.contains_key(key))
            {
                return Err(format!("unknown feature flag `{key}`"));
            }
            match action {
                "on" => {
                    local.0.insert(key.to_string(), FlagValue::Bool(true));
                }
                "off" => {
                    local.0.insert(key.to_string(), FlagValue::Bool(false));
                }
                "reset" => {
                    local.0.remove(key);
                }
                other => {
                    return Err(format!(
                        "invalid flag value `{other}` (expected on, off, or reset)"
                    ));
                }
            }
            let stored = StoredFlagOverrides {
                overrides: local.0.clone(),
            };
            let encoded = ron::ser::to_string_pretty(&stored, ron::ser::PrettyConfig::default())
                .map_err(|error| format!("cannot encode flag overrides: {error}"))?;
            AtomicFile::write_private(&path, encoded.as_bytes())
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            let rows = FlagCatalogSnapshot::from((&declarations, &local, &env)).rows;
            let row = rows
                .into_iter()
                .find(|item| item.key == key)
                .unwrap_or_else(|| FlagCatalogRow {
                    key: key.to_string(),
                    kind: "dev".into(),
                    default: FlagValue::Bool(false),
                    value: FlagValue::Bool(false),
                    override_value: None,
                    enabled: false,
                    source: "default".into(),
                    owner: String::new(),
                    description: String::new(),
                    requires: Vec::new(),
                });
            if vmux_ecs::cli::CliFlag::from((invocation, "json")).0 {
                let output = FlagSetOutput {
                    key: row.key,
                    action: action.to_string(),
                    value: row.value,
                    override_value: row.override_value,
                    enabled: row.enabled,
                    source: row.source,
                    path: path.display().to_string(),
                };
                let rendered = serde_json::to_string_pretty(&output)
                    .map_err(|error| format!("cannot serialize flag state: {error}"))?;
                println!("{rendered}");
            } else {
                println!("{} = {} (source: {})", row.key, row.value, row.source);
            }
            Ok(0)
        })();
        commands.entity(entity).insert(CliResult(outcome));
    }
}
