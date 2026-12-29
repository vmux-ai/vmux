use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_feature::manifest::{FeatureManifest, ManifestLocation};
use vmux_flag::{
    ENV_VAR, FlagDefinition, FlagEnvOverrides, FlagError, FlagKey, FlagKind, FlagLocalOverrides,
    FlagSource, FlagType, FlagValue, ManifestFlagDefinition,
};
use vmux_path::{AtomicFile, BoundedFile, DirectoryEntries};
use vmux_profile::{Paths, Profile};

use crate::platform::{CliEnvConfig, ProcessCliEnv};

const MAX_FLAG_FILE_BYTES: u64 = 1024 * 1024;

pub(crate) struct FlagsCliPlugin;

impl Plugin for FlagsCliPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<CliEnvConfig>() {
            app.insert_resource(CliEnvConfig::from(ProcessCliEnv));
        }
        app.add_systems(Update, (list, set, unset, reset));
    }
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
            } else if let Some(val) = local.0.get(*key)
                && def.is_none_or(|d| FlagType::from(val) == FlagType::from(&d.default))
            {
                (val.clone(), Some(val.clone()), FlagSource::Local)
            } else {
                (default.clone(), None, FlagSource::Default)
            };
            raw_enabled.insert(*key, bool::from(&value));
            raw_entries.insert(*key, (def, default, value, override_value, source));
        }
        let mut rows = Vec::with_capacity(keys.len());
        for key in keys {
            let Some((def, default, value, override_value, source)) = raw_entries.remove(key)
            else {
                continue;
            };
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

impl fmt::Display for FlagSetOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} = {} (source: {})", self.key, self.value, self.source)
    }
}

impl
    TryFrom<(
        &Path,
        &BTreeMap<String, FlagDefinition>,
        &FlagLocalOverrides,
        &FlagEnvOverrides,
        &str,
        &str,
    )> for FlagSetOutput
{
    type Error = String;

    fn try_from(
        (path, declarations, local, env, key, action): (
            &Path,
            &BTreeMap<String, FlagDefinition>,
            &FlagLocalOverrides,
            &FlagEnvOverrides,
            &str,
            &str,
        ),
    ) -> Result<Self, String> {
        AtomicFile::write_encoded_private(path, local, |overrides| String::try_from(overrides))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        let rows = FlagCatalogSnapshot::from((declarations, local, env)).rows;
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
        Ok(Self {
            key: row.key,
            action: action.to_string(),
            value: row.value,
            override_value: row.override_value,
            enabled: row.enabled,
            source: row.source,
            path: path.display().to_string(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FlagResetAllOutput {
    action: String,
    cleared: usize,
    path: String,
}

struct LoadedFlagDeclarations(BTreeMap<String, FlagDefinition>);

impl TryFrom<(&Query<'_, '_, &FeatureManifest>, Option<&str>)> for LoadedFlagDeclarations {
    type Error = String;

    fn try_from(
        (manifests, root_override): (&Query<'_, '_, &FeatureManifest>, Option<&str>),
    ) -> Result<Self, String> {
        let mut flags = BTreeMap::new();
        for manifest in manifests {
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
                let Ok(entries) =
                    DirectoryEntries::try_from(root.join("crates").join(group).as_path())
                        .map(|entries| entries.0)
                else {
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
        Ok(Self(flags))
    }
}

struct LoadedFlagOverrides(PathBuf, FlagLocalOverrides, FlagEnvOverrides);

impl TryFrom<(&CliEnvConfig, Option<&str>)> for LoadedFlagOverrides {
    type Error = String;

    fn try_from((env_config, profile): (&CliEnvConfig, Option<&str>)) -> Result<Self, String> {
        let paths = match profile {
            Some(name) => Paths::for_profile(Profile::named(name)),
            None => Paths::current(),
        };
        let path = paths.storage().flag_overrides();
        let local =
            FlagLocalOverrides::try_from(path.as_path()).map_err(|error| error.to_string())?;
        let env = match env_config.flag_overrides_raw.as_deref() {
            Some(raw) if !raw.trim().is_empty() => FlagEnvOverrides::try_from(raw)
                .map_err(|error| format!("invalid {ENV_VAR}: {error}"))?,
            _ => FlagEnvOverrides::default(),
        };
        Ok(Self(path, local, env))
    }
}

fn list(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    manifests: Query<&FeatureManifest>,
    env_config: Res<CliEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "flags.list" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let outcome = (|| -> Result<u8, String> {
            let declarations = LoadedFlagDeclarations::try_from((&manifests, value("root")))?.0;
            let LoadedFlagOverrides(_, local, env) =
                LoadedFlagOverrides::try_from((&*env_config, value("profile")))?;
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
        commands.entity(entity).insert(CliOutcome(outcome));
    }
}

fn set(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    manifests: Query<&FeatureManifest>,
    env_config: Res<CliEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "flags.set" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let outcome = (|| -> Result<u8, String> {
            let key = value("key").ok_or_else(|| "missing feature flag key".to_string())?;
            if !FlagKey::from(key).is_valid() {
                return Err(FlagError::InvalidKey(key.to_string()).to_string());
            }
            let raw_value = value("value").ok_or_else(|| {
                "missing feature flag value (expected true, false, integer, string, or reset)"
                    .to_string()
            })?;
            let declarations = LoadedFlagDeclarations::try_from((&manifests, value("root")))?.0;
            let LoadedFlagOverrides(path, mut local, env) =
                LoadedFlagOverrides::try_from((&*env_config, value("profile")))?;
            if !declarations.is_empty()
                && !declarations.contains_key(key)
                && !(raw_value == "reset" && local.0.contains_key(key))
            {
                return Err(FlagError::UnknownFlag(key.to_string()).to_string());
            }
            if raw_value == "reset" {
                local.0.remove(key);
            } else {
                let expected = declarations
                    .get(key)
                    .map(|def| FlagType::from(&def.default));
                let parsed = FlagValue::try_from((key, expected, raw_value))
                    .map_err(|error| error.to_string())?;
                local.0.insert(key.to_string(), parsed);
            }
            let output = FlagSetOutput::try_from((
                path.as_path(),
                &declarations,
                &local,
                &env,
                key,
                raw_value,
            ))?;
            if vmux_ecs::cli::CliFlag::from((invocation, "json")).0 {
                let rendered = serde_json::to_string_pretty(&output)
                    .map_err(|error| format!("cannot serialize flag state: {error}"))?;
                println!("{rendered}");
            } else {
                println!("{output}");
            }
            Ok(0)
        })();
        commands.entity(entity).insert(CliOutcome(outcome));
    }
}

fn unset(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    manifests: Query<&FeatureManifest>,
    env_config: Res<CliEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "flags.unset" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let outcome = (|| -> Result<u8, String> {
            let key = value("key").ok_or_else(|| "missing feature flag key".to_string())?;
            if !FlagKey::from(key).is_valid() {
                return Err(FlagError::InvalidKey(key.to_string()).to_string());
            }
            let declarations = LoadedFlagDeclarations::try_from((&manifests, value("root")))?.0;
            let LoadedFlagOverrides(path, mut local, env) =
                LoadedFlagOverrides::try_from((&*env_config, value("profile")))?;
            if !declarations.is_empty()
                && !declarations.contains_key(key)
                && !local.0.contains_key(key)
            {
                return Err(FlagError::UnknownFlag(key.to_string()).to_string());
            }
            local.0.remove(key);
            let output = FlagSetOutput::try_from((
                path.as_path(),
                &declarations,
                &local,
                &env,
                key,
                "unset",
            ))?;
            if vmux_ecs::cli::CliFlag::from((invocation, "json")).0 {
                let rendered = serde_json::to_string_pretty(&output)
                    .map_err(|error| format!("cannot serialize flag state: {error}"))?;
                println!("{rendered}");
            } else {
                println!("{output}");
            }
            Ok(0)
        })();
        commands.entity(entity).insert(CliOutcome(outcome));
    }
}

fn reset(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    manifests: Query<&FeatureManifest>,
    env_config: Res<CliEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "flags.reset" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let outcome = (|| -> Result<u8, String> {
            let declarations = LoadedFlagDeclarations::try_from((&manifests, value("root")))?.0;
            let LoadedFlagOverrides(path, mut local, env) =
                LoadedFlagOverrides::try_from((&*env_config, value("profile")))?;
            let json = vmux_ecs::cli::CliFlag::from((invocation, "json")).0;
            if let Some(key) = value("key") {
                if !FlagKey::from(key).is_valid() {
                    return Err(FlagError::InvalidKey(key.to_string()).to_string());
                }
                if !declarations.is_empty()
                    && !declarations.contains_key(key)
                    && !local.0.contains_key(key)
                {
                    return Err(FlagError::UnknownFlag(key.to_string()).to_string());
                }
                local.0.remove(key);
                let output = FlagSetOutput::try_from((
                    path.as_path(),
                    &declarations,
                    &local,
                    &env,
                    key,
                    "reset",
                ))?;
                if json {
                    let rendered = serde_json::to_string_pretty(&output)
                        .map_err(|error| format!("cannot serialize flag state: {error}"))?;
                    println!("{rendered}");
                } else {
                    println!("{output}");
                }
                return Ok(0);
            }
            let cleared = local.0.len();
            local.0.clear();
            AtomicFile::write_encoded_private(&path, &local, |overrides| {
                String::try_from(overrides)
            })
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            if json {
                let output = FlagResetAllOutput {
                    action: "reset".to_string(),
                    cleared,
                    path: path.display().to_string(),
                };
                let rendered = serde_json::to_string_pretty(&output)
                    .map_err(|error| format!("cannot serialize flag state: {error}"))?;
                println!("{rendered}");
            } else {
                println!("Reset {cleared} local feature flag override(s).");
            }
            Ok(0)
        })();
        commands.entity(entity).insert(CliOutcome(outcome));
    }
}
