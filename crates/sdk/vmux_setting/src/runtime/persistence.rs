use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PreStartup, Startup, Update};
use bevy_ecs::error::{ContextExt, Result as EcsResult, ResultSeverityExt};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use ron::value::RawValue;
use serde::Deserialize;
use serde_json::{Map, Value};
use tracing::{debug, error, info, warn};
use vmux_ecs::time::Debounce;
use vmux_ecs::watch::{
    FileWatch, FileWatchBatch, FileWatchEventKind, FileWatchSet, WatchTargetFile,
};
use vmux_i18n::{CurrentLocale, Locale, OverridesLoaded};
use vmux_manifest::command::ResolvedLocale;
use vmux_manifest::manifest::{FeatureManifest, ParsedManifestSection};
use vmux_manifest::settings::{RawRonFields, SettingsRegistry, SettingsSection, SettingsStore};
pub use vmux_manifest::settings::{SettingsReloaded, SettingsSaveRequest};

use super::save::{SettingsSaveDebounce, SettingsSavePlugin, SettingsSaveSet};
use super::{
    AppearanceSettings, SettingsDefaults, SettingsDocument, SettingsLoadOutcome, SettingsLoadSet,
};
use crate::schema::{FieldSpec, SectionSpec};

#[cfg(test)]
mod tests;

const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SettingsPersistenceSet;

pub(super) struct SettingsPersistencePlugin;

impl Plugin for SettingsPersistencePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SettingsSavePlugin)
            .add_message::<SettingsReloaded>()
            .add_systems(PreStartup, register_manifests)
            .add_systems(Startup, compose_defaults.before(SettingsLoadSet))
            .add_systems(Startup, load_settings.in_set(SettingsLoadSet))
            .add_systems(
                Update,
                reload_settings_on_change
                    .in_set(SettingsPersistenceSet)
                    .after(FileWatchSet::Receive)
                    .after(SettingsSaveSet)
                    .run_if(has_watch_events),
            )
            .add_systems(Update, sync_resolved_locale);
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct OptionalRawRon(pub(super) Option<Box<RawValue>>);

impl<'de> Deserialize<'de> for OptionalRawRon {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Box::<RawValue>::deserialize(deserializer).map(|raw| Self(Some(raw)))
    }
}

#[derive(Component, Clone, Debug, Default, Deserialize)]
pub(crate) struct SettingsManifest {
    #[serde(default)]
    pub sections: Vec<SectionSpec>,
    #[serde(default)]
    pub fields: Vec<FieldSpec>,
    #[serde(default)]
    pub(super) defaults: OptionalRawRon,
}

#[derive(Component, Clone)]
pub(super) struct SettingsFileLocation(pub(super) PathBuf);

fn register_manifests(
    manifests: Populated<(Entity, &FeatureManifest), Added<FeatureManifest>>,
    mut commands: Commands,
) {
    for (entity, manifest) in &manifests {
        match ParsedManifestSection::<SettingsManifest>::try_from(&manifest.settings) {
            Ok(ParsedManifestSection(Some(settings))) => {
                commands.entity(entity).insert(settings);
            }
            Ok(ParsedManifestSection(None)) => {}
            Err(error) => {
                error!("settings: feature manifest is invalid: {error}");
            }
        }
    }
}

fn compose_defaults(world: &mut World) {
    let entries = world
        .query::<&SettingsRegistry>()
        .iter(world)
        .next()
        .map(|reg| reg.entries.clone())
        .unwrap_or_default();
    let mut query = world.query::<(Option<&Name>, &FeatureManifest, Option<&SettingsManifest>)>();
    let mut manifests = query
        .iter(world)
        .map(|(name, feature, settings)| {
            (
                name.map(Name::as_str).unwrap_or_default().to_string(),
                feature.clone(),
                settings.and_then(|s| s.defaults.0.as_ref().map(|raw| raw.get_ron().to_string())),
            )
        })
        .collect::<Vec<_>>();
    manifests.sort_by(|left, right| left.0.cmp(&right.0));

    let mut values = Map::new();
    for entry in &entries {
        if let Err(error) = (entry.write_default)(&mut values) {
            warn!("settings: default init failed: {error}");
        }
    }
    for (_, _, raw_defaults) in &manifests {
        let Some(raw) = raw_defaults else {
            continue;
        };
        match RawRonFields::try_from(raw.as_str()) {
            Ok(fields) => {
                for entry in &entries {
                    if let Err(error) = (entry.apply_ron_to_map)(&mut values, &fields.0) {
                        warn!("settings: manifest defaults apply failed: {error}");
                    }
                }
            }
            Err(error) => warn!("settings: invalid manifest defaults RON: {error}"),
        }
    }
    let feature_refs: Vec<&FeatureManifest> = manifests.iter().map(|(_, f, _)| f).collect();
    for entry in &entries {
        if let Err(error) = (entry.seed_from_manifests)(&mut values, &feature_refs) {
            warn!("settings: seed from manifests failed: {error}");
        }
    }
    if let Some(mut defaults) = world
        .query::<&mut SettingsDefaults>()
        .iter_mut(world)
        .next()
    {
        defaults.values = values;
    } else {
        world.spawn((Name::new("Settings defaults"), SettingsDefaults { values }));
    }
}

fn load_settings(world: &mut World) {
    let defaults = world
        .query::<&SettingsDefaults>()
        .iter(world)
        .next()
        .map(|d| d.values.clone())
        .unwrap_or_default();
    let entries = world
        .query::<&SettingsRegistry>()
        .iter(world)
        .next()
        .map(|r| r.entries.clone())
        .unwrap_or_default();
    let registry = SettingsRegistry {
        entries: entries.clone(),
    };
    let profile_paths = {
        let mut q = world
            .query_filtered::<&vmux_profile::ProfileDirectories, With<vmux_profile::ActiveProfile>>(
            );
        q.iter(world).next().map(|dirs| dirs.0.clone())
    };
    let config_path = profile_paths
        .as_ref()
        .map(|paths| PathBuf::from(vmux_profile::SettingsFile(paths)));
    let runtime_entity = {
        let mut q = world.query_filtered::<Entity, With<LastSelfWriteHash>>();
        q.iter(world).next()
    };

    let mut values = defaults.clone();
    let mut extra_ron = BTreeMap::new();
    let mut migrate = false;
    let mut active_path = None;
    if let Some(path) = config_path
        && vmux_path::ParentDirEnsured::try_from(path.as_ref())
            .map(|_| ())
            .is_ok()
    {
        active_path = Some(path.clone());
        if let Ok(source) =
            String::try_from(vmux_path::BoundedSymlink(path.as_ref(), MAX_SETTINGS_BYTES))
        {
            if let Some(entity) = runtime_entity
                && let Some(mut hash) = world.get_mut::<LastSelfWriteHash>(entity)
            {
                *hash = LastSelfWriteHash::from(source.as_bytes());
            }
            match SettingsLoadOutcome::try_from((&registry, &defaults, source.as_str())) {
                Ok(outcome) => {
                    values = outcome.values;
                    extra_ron = outcome.extra_ron;
                    migrate = outcome.needs_migration;
                }
                Err(error) => {
                    warn!(
                        "Ignoring invalid config {}: {error}; using feature defaults",
                        path.display()
                    );
                }
            }
        }
    }

    for entry in &entries {
        if let Err(error) = (entry.sync_from_map)(world, &values) {
            warn!("settings: sync section on load failed: {error}");
        }
    }
    CommitLoadedSettings {
        values,
        extra_ron,
        locale_dir: profile_paths
            .as_ref()
            .map(|paths| paths.config.join("locales")),
    }
    .apply(world);
    if migrate {
        world.write_message(SettingsSaveRequest);
    }

    if let (Some(entity), Some(path)) = (runtime_entity, active_path) {
        let watch_dir = path.parent().map(Path::to_path_buf);
        world
            .entity_mut(entity)
            .insert(SettingsFileLocation(path.clone()));
        if let Some(dir) = watch_dir {
            info!("Watching {} for changes", path.display());
            world
                .entity_mut(entity)
                .insert((FileWatch::non_recursive(dir), WatchTargetFile::from(&path)));
        }
    }
}

struct CommitLoadedSettings {
    values: Map<String, Value>,
    extra_ron: BTreeMap<String, String>,
    locale_dir: Option<PathBuf>,
}

impl Command for CommitLoadedSettings {
    type Out = ();

    fn apply(self, world: &mut World) {
        let store = world
            .query_filtered::<Entity, With<SettingsStore>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| world.spawn((Name::new("Settings"), SettingsStore)).id());
        let doc_entity = world
            .query_filtered::<Entity, With<SettingsDocument>>()
            .iter(world)
            .next()
            .unwrap_or(store);
        world.entity_mut(doc_entity).insert(SettingsDocument {
            values: self.values,
            extra_ron: self.extra_ron,
            pending_push: false,
        });
        let locale_str = AppearanceSettings::get_in(world)
            .map_or_else(|| "system".to_string(), |a| a.locale.clone());
        let locale = Locale::from(Some(&locale_str));
        if let Some(dir) = self.locale_dir {
            let _ = OverridesLoaded::from((&locale, &dir));
        }
        let _ = CurrentLocale::from(&locale);
        let locale_entity = world
            .query_filtered::<Entity, With<ResolvedLocale>>()
            .iter(world)
            .next()
            .unwrap_or(store);
        world
            .entity_mut(locale_entity)
            .insert(ResolvedLocale(locale));
    }
}

fn has_watch_events(batches: Option<Res<Messages<FileWatchBatch>>>) -> bool {
    batches.is_some_and(|messages| !messages.is_empty())
}

fn reload_settings_on_change(world: &mut World) -> EcsResult {
    let watched = world
        .query::<(Entity, &SettingsFileLocation)>()
        .iter(world)
        .next()
        .map(|(entity, loc)| (entity, loc.0.clone()));
    let batches: Vec<FileWatchBatch> = world
        .get_resource_mut::<Messages<FileWatchBatch>>()
        .map(|mut messages| messages.drain().collect())
        .unwrap_or_default();
    let Some((runtime_entity, path)) = watched else {
        return Ok(());
    };
    let matched = batches.iter().any(|batch| {
        batch.watcher == runtime_entity
            && (batch.need_rescan
                || batch.changes.iter().any(|(_, kind)| {
                    matches!(
                        kind,
                        FileWatchEventKind::Created
                            | FileWatchEventKind::Modified
                            | FileWatchEventKind::Renamed
                    )
                }))
    });
    if world
        .get::<Debounce<SettingsSaveDebounce>>(runtime_entity)
        .is_some()
        || !matched
    {
        return Ok(());
    }
    let text = String::try_from(vmux_path::BoundedSymlink(path.as_ref(), MAX_SETTINGS_BYTES))
        .context("Settings reload failed (read error)")
        .warn()?;
    let current_hash = LastSelfWriteHash::from(text.as_bytes());
    if world.get::<LastSelfWriteHash>(runtime_entity) == Some(&current_hash) {
        debug!("settings: skipping reload (matches last self-write)");
        return Ok(());
    }
    let defaults = world
        .query::<&SettingsDefaults>()
        .iter(world)
        .next()
        .map(|d| d.values.clone())
        .unwrap_or_default();
    let registry = world
        .query::<&SettingsRegistry>()
        .iter(world)
        .next()
        .cloned()
        .unwrap_or_default();
    let outcome = SettingsLoadOutcome::try_from((&registry, &defaults, text.as_str()))
        .context("Settings reload failed (parse error)")
        .warn()?;
    info!("Settings reloaded from {}", path.display());
    for entry in &registry.entries {
        if let Err(e) = (entry.sync_from_map)(world, &outcome.values) {
            warn!("settings: sync section on reload failed: {e}");
        }
    }
    CommitLoadedSettings {
        values: outcome.values,
        extra_ron: outcome.extra_ron,
        locale_dir: path.parent().map(|parent| parent.join("locales")),
    }
    .apply(world);
    if let Some(mut hash) = world.get_mut::<LastSelfWriteHash>(runtime_entity) {
        *hash = current_hash;
    }
    if world.contains_resource::<Messages<SettingsReloaded>>() {
        world.write_message(SettingsReloaded);
    }
    Ok(())
}

fn sync_resolved_locale(
    If(appearance): If<Single<&AppearanceSettings, Changed<AppearanceSettings>>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    mut resolved_locales: Populated<&mut ResolvedLocale>,
) {
    let Some(mut resolved_locale) = resolved_locales.iter_mut().next() else {
        return;
    };
    let next = Locale::from(Some(&appearance.locale));
    if resolved_locale.0 == next {
        return;
    }
    if let Ok(profile) = profiles.single() {
        let _ = OverridesLoaded::from((&next, &profile.directories.0.config.join("locales")));
    }
    let _ = CurrentLocale::from(&next);
    resolved_locale.0 = next;
}

#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastSelfWriteHash(pub Option<u64>);

impl From<&[u8]> for LastSelfWriteHash {
    fn from(bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self(Some(hasher.finish()))
    }
}

#[derive(Message, Debug, Clone)]
pub(super) struct SettingsWriteRequest {
    pub ron_bytes: String,
}
