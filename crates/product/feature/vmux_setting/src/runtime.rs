use std::collections::BTreeMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::not;
use bevy_ecs::system::SystemParam;
use serde_json::{Map, Value};
use tracing::warn;
use vmux_ecs::watch::FileWatchPlugin;
pub use vmux_feature::settings::SettingsLoadSet;
use vmux_feature::settings::{RawRonFields, SettingsPath, SettingsRegistry, SettingsSectionPlugin};

pub use general::{
    AppearanceSettings, ColorScheme, DefaultShell, GeneralSettings, MonospaceFont, UpdateChannel,
};
#[cfg(feature = "host")]
pub(crate) use persistence::SettingsManifest;
pub use persistence::{LastSelfWriteHash, SettingsReloaded, SettingsSaveRequest};
use persistence::{
    SettingsPersistencePlugin, SettingsPersistenceSet, SettingsSaveDebounce, SettingsWriteRequest,
};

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
        .init_resource::<SettingsDocument>()
        .init_resource::<SettingsDefaults>()
        .init_resource::<DefaultShell>()
        .init_resource::<MonospaceFont>()
        .init_resource::<vmux_ecs::AppearanceState>()
        .init_resource::<vmux_command::ResolvedLocale>()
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
        .add_systems(
            Startup,
            sync_appearance_state
                .after(SettingsLoadSet)
                .run_if(resource_exists_and_changed::<AppearanceSettings>),
        )
        .add_systems(
            Update,
            pull_sections_into_document
                .in_set(SettingsSyncSet::Pull)
                .run_if(resource_exists::<SettingsRegistry>)
                .run_if(not(document_pending_push)),
        )
        .add_systems(
            Update,
            push_document_to_sections
                .in_set(SettingsSyncSet::Push)
                .run_if(document_pending_push),
        )
        .add_systems(
            Update,
            sync_appearance_state
                .after(SettingsPersistenceSet)
                .run_if(resource_exists_and_changed::<AppearanceSettings>),
        );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSyncSet {
    Pull,
    Push,
}

#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct SettingsDocument {
    pub values: Map<String, Value>,
    pub extra_ron: BTreeMap<String, String>,
    pub pending_push: bool,
}

#[derive(Resource, Clone, Debug, Default, PartialEq)]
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
pub struct SettingsSparseCodec<'w> {
    registry: Res<'w, SettingsRegistry>,
    document: Res<'w, SettingsDocument>,
    defaults: Res<'w, SettingsDefaults>,
}

impl SettingsSparseCodec<'_> {
    pub fn encode(&self) -> Result<String, String> {
        Self::encode_from(
            &self.registry,
            &self.document.values,
            &self.defaults.values,
            &self.document.extra_ron,
        )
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
    pub(crate) fn watch_matches(
        path: &std::path::Path,
        events: &[vmux_ecs::watch::FileWatchEvent],
    ) -> bool {
        let file = std::path::PathBuf::from(vmux_path::PathIdentity::resolve(path));
        let dir = path
            .parent()
            .map(|p| std::path::PathBuf::from(vmux_path::PathIdentity::resolve(p)));
        events.iter().any(|ev| {
            if ev.error.is_some() {
                return false;
            }
            if ev.need_rescan {
                return ev.paths.is_empty()
                    || ev.paths.iter().any(|c| {
                        let r = vmux_path::PathIdentity::resolve(c);
                        file.starts_with(r.as_path())
                            || r.as_path().starts_with(&file)
                            || dir.as_deref().is_some_and(|d| {
                                d.starts_with(r.as_path()) || r.as_path().starts_with(d)
                            })
                    });
            }
            matches!(
                ev.kind,
                vmux_ecs::watch::FileWatchEventKind::Created
                    | vmux_ecs::watch::FileWatchEventKind::Modified
                    | vmux_ecs::watch::FileWatchEventKind::Renamed
            ) && ev.paths.iter().any(|c| {
                let r = vmux_path::PathIdentity::resolve(c);
                r.as_path() == file || dir.as_deref().is_some_and(|d| r.as_path() == d)
            })
        })
    }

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
    commands.spawn((
        Name::new("Settings runtime"),
        LastSelfWriteHash::default(),
        SettingsSaveDebounce::default(),
    ));
}

fn document_pending_push(document: Option<Res<SettingsDocument>>) -> bool {
    document.is_some_and(|doc| doc.pending_push)
}

fn sync_appearance_state(
    appearance: Res<AppearanceSettings>,
    mut state: ResMut<vmux_ecs::AppearanceState>,
) {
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
        .get_resource::<SettingsRegistry>()
        .map(|reg| reg.entries.clone())
    else {
        return;
    };
    let mut values = world
        .get_resource::<SettingsDocument>()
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
        if let Some(mut doc) = world.get_resource_mut::<SettingsDocument>() {
            doc.values = values;
        } else {
            world.insert_resource(SettingsDocument {
                values,
                extra_ron: BTreeMap::new(),
                pending_push: false,
            });
        }
    }
}

fn push_document_to_sections(world: &mut World) {
    let values = {
        let mut doc = world.resource_mut::<SettingsDocument>();
        doc.bypass_change_detection().pending_push = false;
        doc.values.clone()
    };
    let Some(entries) = world
        .get_resource::<SettingsRegistry>()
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
