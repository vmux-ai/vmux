use std::collections::BTreeMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::{any_with_component, not};
use bevy_ecs::system::SystemParam;
use serde_json::{Map, Value};
use tracing::warn;
use vmux_ecs::watch::FileWatchPlugin;
use vmux_feature::settings::{
    RawRonFields, SettingsPath, SettingsRegistry, SettingsSectionPlugin, SettingsStore,
};
pub use vmux_feature::settings::{SettingsDocument, SettingsLoadSet};

use general::ProcessDefaultShell;
pub use general::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, MonospaceFont, UpdateChannel,
};
#[cfg(feature = "host")]
pub(crate) use persistence::SettingsManifest;
pub use persistence::{LastSelfWriteHash, SettingsReloaded, SettingsSaveRequest};
use persistence::{SettingsPersistencePlugin, SettingsPersistenceSet, SettingsWriteRequest};

mod general;
mod persistence;
mod save;
#[cfg(test)]
mod tests;

pub struct SettingsRuntimePlugin;

impl Plugin for SettingsRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SettingsSectionPlugin::<GeneralSettings>::default(),
            SettingsSectionPlugin::<AppearanceSettings>::default(),
            FileWatchPlugin,
            SettingsPersistencePlugin,
        ))
        .add_message::<SettingsWriteRequest>()
        .add_message::<SettingsSaveRequest>()
        .add_message::<SettingsReloaded>()
        .configure_sets(
            Startup,
            SettingsLoadSet.before(vmux_ecs::LayoutStartupSet::Window),
        )
        .configure_sets(
            Update,
            (
                SettingsSyncSet::Pull,
                SettingsSyncSet::Push,
                SettingsPersistenceSet,
            )
                .chain(),
        )
        .add_systems(Startup, spawn_settings_runtime.before(SettingsLoadSet))
        .add_systems(Startup, sync_appearance_state.after(SettingsLoadSet))
        .add_systems(
            Update,
            pull_sections_into_document
                .in_set(SettingsSyncSet::Pull)
                .run_if(any_with_component::<SettingsRegistry>)
                .run_if(not(document_pending_push)),
        )
        .add_systems(
            Update,
            push_document_to_sections
                .in_set(SettingsSyncSet::Push)
                .run_if(document_pending_push),
        )
        .add_systems(Update, sync_appearance_state.after(SettingsPersistenceSet));
        let world = app.world_mut();
        let store = world
            .query_filtered::<Entity, With<SettingsStore>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| world.spawn((Name::new("Settings"), SettingsStore)).id());
        if world
            .query::<&SettingsDocument>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(store).insert(SettingsDocument::default());
        }
        if world.query::<&DefaultShell>().iter(world).next().is_none() {
            world
                .entity_mut(store)
                .insert(DefaultShell::from(ProcessDefaultShell));
        }
        if world.query::<&MonospaceFont>().iter(world).next().is_none() {
            world.entity_mut(store).insert(MonospaceFont::default());
        }
        if world
            .query::<&vmux_ecs::AppearanceState>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(store)
                .insert(vmux_ecs::AppearanceState::default());
        }
        if world
            .query::<&vmux_feature::command::ResolvedLocale>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(store)
                .insert(vmux_feature::command::ResolvedLocale::default());
        }
        if world
            .query::<&SettingsDefaults>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Settings defaults"), SettingsDefaults::default()));
        }
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSyncSet {
    Pull,
    Push,
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct SettingsDefaults {
    pub values: Map<String, Value>,
}

pub struct SettingsPatch {
    pub path: String,
    pub value: Value,
    pub from_agent: bool,
}

impl SettingsPatch {
    pub fn apply(
        self,
        registry: &SettingsRegistry,
        document: &mut SettingsDocument,
    ) -> Result<(), String> {
        let parsed = SettingsPath::try_from(self.path.as_str()).map_err(|e| e.to_string())?;
        if self.from_agent
            && registry
                .entries
                .iter()
                .any(|entry| (entry.is_restricted_path)(&self.path))
        {
            return Err(format!(
                "update_settings: {} can only be changed in Settings",
                self.path
            ));
        }
        let mut root = Value::Object(document.values.clone());
        parsed
            .set(&mut root, self.value)
            .map_err(|e| e.to_string())?;
        let Value::Object(mut candidate) = root else {
            return Err("settings root must be an object".to_string());
        };
        if let Some(top_key) = parsed.top_key() {
            for entry in &registry.entries {
                if !entry.owns_key(top_key) {
                    continue;
                }
                (entry.validate_and_normalize)(&mut candidate, &self.path)
                    .map_err(|e| e.to_string())?;
                if self.from_agent && (entry.restricted_update)(&document.values, &candidate) {
                    return Err(format!(
                        "update_settings: {} can only be changed in Settings",
                        self.path
                    ));
                }
            }
        }
        document.values = candidate;
        document.pending_push = true;
        Ok(())
    }
}

#[derive(SystemParam)]
pub struct SettingsSparseCodec<'w, 's> {
    registries: Query<'w, 's, &'static SettingsRegistry>,
    documents: Query<'w, 's, &'static SettingsDocument>,
    defaults: Query<'w, 's, &'static SettingsDefaults>,
}

impl SettingsSparseCodec<'_, '_> {
    pub fn encode(&self) -> Result<String, String> {
        let Some(registry) = self.registries.iter().next() else {
            return Err("settings registry unavailable".to_string());
        };
        let Some(document) = self.documents.iter().next() else {
            return Err("settings document unavailable".to_string());
        };
        let empty = Map::new();
        let defaults = self
            .defaults
            .iter()
            .next()
            .map_or(&empty, |defaults| &defaults.values);
        Self::encode_from(registry, &document.values, defaults, &document.extra_ron)
    }

    pub fn encode_from(
        registry: &SettingsRegistry,
        values: &Map<String, Value>,
        defaults: &Map<String, Value>,
        extra_ron: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        let mut parts = Vec::new();
        for entry in &registry.entries {
            for (key, encoded) in
                (entry.sparse_ron_entries)(values, defaults).map_err(|error| error.to_string())?
            {
                parts.push(format!("    {key}: {encoded},"));
            }
        }
        for (key, raw) in extra_ron {
            if !registry.entries.iter().any(|entry| entry.owns_key(key)) {
                parts.push(format!("    {key}: {raw},"));
            }
        }
        if parts.is_empty() {
            return Ok("()\n".to_string());
        }
        Ok(format!("(\n{}\n)\n", parts.join("\n")))
    }
}

pub(crate) struct SettingsLoadOutcome {
    pub(crate) values: Map<String, Value>,
    pub(crate) extra_ron: BTreeMap<String, String>,
    pub(crate) needs_migration: bool,
}

impl SettingsLoadOutcome {
    pub(crate) fn parse(
        registry: &SettingsRegistry,
        defaults: &Map<String, Value>,
        source: &str,
    ) -> Result<Self, String> {
        let raw = RawRonFields::try_from(source)?;
        let needs_migration = registry
            .entries
            .iter()
            .any(|entry| (entry.needs_migration)(&raw.0));
        let mut values = defaults.clone();
        for entry in &registry.entries {
            (entry.apply_ron_to_map)(&mut values, &raw.0).map_err(|error| error.to_string())?;
        }
        let mut extra_ron = BTreeMap::new();
        for (key, val) in raw.0 {
            if !registry.entries.iter().any(|entry| entry.owns_key(&key)) {
                extra_ron.insert(key, val);
            }
        }
        Ok(Self {
            values,
            extra_ron,
            needs_migration,
        })
    }
}

fn spawn_settings_runtime(mut commands: Commands) {
    commands.spawn((Name::new("Settings runtime"), LastSelfWriteHash::default()));
}

fn document_pending_push(documents: Query<&SettingsDocument>) -> bool {
    documents.iter().next().is_some_and(|doc| doc.pending_push)
}

fn sync_appearance_state(
    appearance: Query<&AppearanceSettings, Changed<AppearanceSettings>>,
    mut states: Query<&mut vmux_ecs::AppearanceState>,
) {
    let Ok(appearance) = appearance.single() else {
        return;
    };
    let Some(mut state) = states.iter_mut().next() else {
        return;
    };
    let next = vmux_ecs::AppearanceState {
        mode: appearance.mode,
        preset: appearance.preset.as_str().to_string(),
        project_icon: appearance.project_icon,
        locale: appearance.locale.clone(),
    };
    if *state != next {
        *state = next;
    }
}

fn pull_sections_into_document(world: &mut World) {
    let Some(entries) = world
        .query::<&SettingsRegistry>()
        .iter(world)
        .next()
        .map(|reg| reg.entries.clone())
    else {
        return;
    };
    let mut values = world
        .query::<&SettingsDocument>()
        .iter(world)
        .next()
        .map(|doc| doc.values.clone())
        .unwrap_or_default();
    let mut changed = false;
    for entry in &entries {
        match (entry.snapshot_into_map)(world, &mut values) {
            Ok(updated) => changed |= updated,
            Err(error) => warn!("settings: snapshot failed: {error}"),
        }
    }
    if changed {
        if let Some(mut doc) = world
            .query::<&mut SettingsDocument>()
            .iter_mut(world)
            .next()
        {
            doc.values = values;
        } else {
            let store = world
                .query_filtered::<Entity, With<SettingsStore>>()
                .iter(world)
                .next()
                .unwrap_or_else(|| world.spawn((Name::new("Settings"), SettingsStore)).id());
            world.entity_mut(store).insert(SettingsDocument {
                values,
                extra_ron: BTreeMap::new(),
                pending_push: false,
            });
        }
    }
}

fn push_document_to_sections(world: &mut World) {
    let Some(values) = world
        .query::<&mut SettingsDocument>()
        .iter_mut(world)
        .next()
        .map(|mut doc| {
            doc.bypass_change_detection().pending_push = false;
            doc.values.clone()
        })
    else {
        return;
    };
    let Some(entries) = world
        .query::<&SettingsRegistry>()
        .iter(world)
        .next()
        .map(|reg| reg.entries.clone())
    else {
        return;
    };
    for entry in &entries {
        if let Err(error) = (entry.sync_from_map)(world, &values) {
            warn!("settings: sync section failed: {error}");
        }
    }
}
