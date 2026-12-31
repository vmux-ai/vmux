use std::collections::BTreeMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::{any_with_component, not};
use serde_json::{Map, Value};
use tracing::warn;
use vmux_ecs::watch::FileWatchPlugin;
use vmux_manifest::command::ResolvedLocale;
use vmux_manifest::settings::{
    RawRonFields, SettingsPath, SettingsPathStep, SettingsRegistry, SettingsSectionPlugin,
    SettingsStore,
};
pub use vmux_manifest::settings::{SettingsDocument, SettingsLoadSet};

use general::ProcessDefaultShell;
pub use general::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, MonospaceFont,
    RecordingSettings, UpdateChannel,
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
            SettingsSectionPlugin::<RecordingSettings>::default(),
            FileWatchPlugin,
            SettingsPersistencePlugin,
        ))
        .add_message::<SettingsWriteRequest>()
        .add_message::<SettingsSaveRequest>()
        .add_message::<SettingsReloaded>()
        .configure_sets(
            Startup,
            SettingsLoadSet.before(vmux_contract::LayoutStartupSet::Window),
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
            .query::<&vmux_contract::AppearanceState>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(store)
                .insert(vmux_contract::AppearanceState::default());
        }
        if world
            .query::<&ResolvedLocale>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(store).insert(ResolvedLocale::default());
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
        let mut candidate = SettingsDocument::try_from((&parsed, &*document, self.value))
            .map_err(|e| e.to_string())?
            .values;
        if let Some(SettingsPathStep::Field(top_key)) = parsed.0.first() {
            let top_key = top_key.as_str();
            for entry in &registry.entries {
                let owns = match entry.key {
                    Some(owned) => owned == top_key,
                    None => entry.root_keys.contains(&top_key),
                };
                if !owns {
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

impl
    TryFrom<(
        &SettingsRegistry,
        &Map<String, Value>,
        &Map<String, Value>,
        &BTreeMap<String, String>,
    )> for SettingsWriteRequest
{
    type Error = String;

    fn try_from(
        (registry, values, defaults, extra_ron): (
            &SettingsRegistry,
            &Map<String, Value>,
            &Map<String, Value>,
            &BTreeMap<String, String>,
        ),
    ) -> Result<Self, Self::Error> {
        let mut parts = Vec::new();
        for entry in &registry.entries {
            for (key, encoded) in
                (entry.sparse_ron_entries)(values, defaults).map_err(|error| error.to_string())?
            {
                parts.push(format!("    {key}: {encoded},"));
            }
        }
        for (key, raw) in extra_ron {
            let key_str = key.as_str();
            if !registry.entries.iter().any(|entry| match entry.key {
                Some(owned) => owned == key_str,
                None => entry.root_keys.contains(&key_str),
            }) {
                parts.push(format!("    {key}: {raw},"));
            }
        }
        let ron_bytes = if parts.is_empty() {
            "()\n".to_string()
        } else {
            format!("(\n{}\n)\n", parts.join("\n"))
        };
        Ok(Self { ron_bytes })
    }
}

pub(crate) struct SettingsLoadOutcome {
    pub(crate) values: Map<String, Value>,
    pub(crate) extra_ron: BTreeMap<String, String>,
    pub(crate) needs_migration: bool,
}

impl TryFrom<(&SettingsRegistry, &Map<String, Value>, &str)> for SettingsLoadOutcome {
    type Error = String;

    fn try_from(
        (registry, defaults, source): (&SettingsRegistry, &Map<String, Value>, &str),
    ) -> Result<Self, Self::Error> {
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
            let key_str = key.as_str();
            if !registry.entries.iter().any(|entry| match entry.key {
                Some(owned) => owned == key_str,
                None => entry.root_keys.contains(&key_str),
            }) {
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
    If(appearance): If<Single<&AppearanceSettings, Changed<AppearanceSettings>>>,
    mut states: Populated<&mut vmux_contract::AppearanceState>,
) {
    let Some(mut state) = states.iter_mut().next() else {
        return;
    };
    let next = vmux_contract::AppearanceState {
        mode: appearance.mode,
        preset: appearance.preset.as_ref().to_string(),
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
