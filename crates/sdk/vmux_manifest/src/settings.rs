use std::any::TypeId;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::component::Mutable;
use bevy_ecs::prelude::{Component, Entity, Message, Mut, Name, SystemSet, With, World};
use ron::extensions::Extensions;
use ron::ser::{self, PrettyConfig};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::manifest::FeatureManifest;

pub use patch::{
    AppearanceSettings, ApplyValueRequest, CheckForUpdatesRequest, EditDraftRequest,
    FilterQueryRequest, ResetValueRequest, SettingsPatch, SettingsPatchApplied, SettingsSyncSet,
};
pub use path::{SettingsPath, SettingsPathError, SettingsPathStep};
pub use ron_fields::{RawRonFields, RawRonKeys};

mod patch;
mod path;
mod ron_fields;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsError {
    InvalidRon { section: String, detail: String },
    JsonCodecFailed(String),
    MergeFailed { section: String, detail: String },
    RonSerializeFailed(String),
    InvalidValue { section: String, detail: String },
    RootNotObject,
    ValidationFailed(String),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRon { section, detail } => {
                write!(formatter, "invalid RON for {section}: {detail}")
            }
            Self::JsonCodecFailed(detail) => {
                write!(formatter, "settings to JSON failed: {detail}")
            }
            Self::MergeFailed { section, detail } => {
                write!(formatter, "settings merge failed for {section}: {detail}")
            }
            Self::RonSerializeFailed(detail) => {
                write!(formatter, "RON serialize failed: {detail}")
            }
            Self::InvalidValue { section, detail } => {
                write!(formatter, "invalid {section}: {detail}")
            }
            Self::RootNotObject => {
                formatter.write_str("root settings section must serialize to object")
            }
            Self::ValidationFailed(detail) => formatter.write_str(detail),
        }
    }
}

impl Error for SettingsError {}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsStore;

pub trait SettingsSection:
    Component<Mutability = Mutable>
    + Serialize
    + DeserializeOwned
    + Default
    + Clone
    + PartialEq
    + Send
    + Sync
    + 'static
{
    const KEY: Option<&'static str>;
    const ROOT_KEYS: &'static [&'static str] = &[];

    fn normalize(&mut self) {}

    fn validate_update(&mut self, _path: &str) -> Result<(), SettingsError> {
        Ok(())
    }

    fn seed_from_manifests(&mut self, _manifests: &[&FeatureManifest]) {}

    fn needs_migration(_raw_fields: &BTreeMap<String, String>) -> bool {
        false
    }

    fn is_restricted_agent_path(_path: &str) -> bool {
        false
    }

    fn restricted_agent_update(&self, _after: &Self) -> bool {
        false
    }

    fn apply_ron(&mut self, raw_fields: &BTreeMap<String, String>) -> Result<(), SettingsError> {
        let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
        match Self::KEY {
            Some(key) => {
                let Some(raw) = raw_fields.get(key) else {
                    return Ok(());
                };
                let incoming: Self =
                    options
                        .from_str(raw)
                        .map_err(|error| SettingsError::InvalidRon {
                            section: format!("section '{key}'"),
                            detail: error.to_string(),
                        })?;
                let present = RawRonKeys::try_from(raw.as_str()).map_err(|detail| {
                    SettingsError::InvalidRon {
                        section: format!("section '{key}'"),
                        detail,
                    }
                })?;
                let mut current_json = serde_json::to_value(&*self)
                    .map_err(|error| SettingsError::JsonCodecFailed(error.to_string()))?;
                let incoming_json = serde_json::to_value(&incoming)
                    .map_err(|error| SettingsError::JsonCodecFailed(error.to_string()))?;
                if let (Some(cur_map), Some(inc_map)) =
                    (current_json.as_object_mut(), incoming_json.as_object())
                {
                    for field in &present.0 {
                        if let Some(value) = inc_map.get(field) {
                            cur_map.insert(field.clone(), value.clone());
                        }
                    }
                    *self = serde_json::from_value(current_json).map_err(|error| {
                        SettingsError::MergeFailed {
                            section: format!("'{key}'"),
                            detail: error.to_string(),
                        }
                    })?;
                } else {
                    *self = incoming;
                }
                self.normalize();
                Ok(())
            }
            None => {
                let mut parts = Vec::new();
                let mut present = Vec::new();
                for key in Self::ROOT_KEYS {
                    if let Some(raw) = raw_fields.get(*key) {
                        parts.push(format!("{key}: {raw}"));
                        present.push(*key);
                    }
                }
                if parts.is_empty() {
                    self.normalize();
                    return Ok(());
                }
                let snippet = format!("({})", parts.join(", "));
                let incoming: Self =
                    options
                        .from_str(&snippet)
                        .map_err(|error| SettingsError::InvalidRon {
                            section: "root section".to_string(),
                            detail: error.to_string(),
                        })?;
                let mut current_json = serde_json::to_value(&*self)
                    .map_err(|error| SettingsError::JsonCodecFailed(error.to_string()))?;
                let incoming_json = serde_json::to_value(&incoming)
                    .map_err(|error| SettingsError::JsonCodecFailed(error.to_string()))?;
                if let (Some(cur_map), Some(inc_map)) =
                    (current_json.as_object_mut(), incoming_json.as_object())
                {
                    for key in present {
                        if let Some(value) = inc_map.get(key) {
                            cur_map.insert(key.to_string(), value.clone());
                        }
                    }
                    *self = serde_json::from_value(current_json).map_err(|error| {
                        SettingsError::MergeFailed {
                            section: "root".to_string(),
                            detail: error.to_string(),
                        }
                    })?;
                }
                self.normalize();
                Ok(())
            }
        }
    }

    fn sparse_ron_entries(&self, default: &Self) -> Result<Vec<(String, String)>, SettingsError> {
        let cur = serde_json::to_value(self)
            .map_err(|error| SettingsError::JsonCodecFailed(error.to_string()))?;
        let def = serde_json::to_value(default)
            .map_err(|error| SettingsError::JsonCodecFailed(error.to_string()))?;
        match Self::KEY {
            Some(key) => {
                if cur == def {
                    return Ok(Vec::new());
                }
                let encoded = ser::to_string_pretty(self, PrettyConfig::default())
                    .map_err(|error| SettingsError::RonSerializeFailed(error.to_string()))?;
                Ok(vec![(key.to_string(), encoded)])
            }
            None => {
                let Some(cur_obj) = cur.as_object() else {
                    return Ok(Vec::new());
                };
                let def_obj = def.as_object();
                let mut out = Vec::new();
                let full_ron = ser::to_string(self)
                    .map_err(|error| SettingsError::RonSerializeFailed(error.to_string()))?;
                let raw_map = RawRonFields::try_from(full_ron.as_str()).map_err(|detail| {
                    SettingsError::InvalidRon {
                        section: "root section".to_string(),
                        detail,
                    }
                })?;
                for key in Self::ROOT_KEYS {
                    let cur_field = cur_obj.get(*key);
                    let def_field = def_obj.and_then(|map| map.get(*key));
                    if cur_field != def_field
                        && let Some(raw) = raw_map.0.get(*key)
                    {
                        out.push(((*key).to_string(), raw.clone()));
                    }
                }
                Ok(out)
            }
        }
    }

    fn read_from_map(map: &Map<String, Value>) -> Result<Self, SettingsError> {
        match Self::KEY {
            Some(key) => match map.get(key) {
                Some(value) => serde_json::from_value(value.clone()).map_err(|error| {
                    SettingsError::InvalidValue {
                        section: format!("value for '{key}'"),
                        detail: error.to_string(),
                    }
                }),
                None => Ok(Self::default()),
            },
            None => {
                let mut subset = Map::new();
                for key in Self::ROOT_KEYS {
                    if let Some(value) = map.get(*key) {
                        subset.insert((*key).to_string(), value.clone());
                    }
                }
                serde_json::from_value(Value::Object(subset)).map_err(|error| {
                    SettingsError::InvalidValue {
                        section: "root settings value".to_string(),
                        detail: error.to_string(),
                    }
                })
            }
        }
    }

    fn write_to_map(&self, map: &mut Map<String, Value>) -> Result<(), SettingsError> {
        let encoded = serde_json::to_value(self)
            .map_err(|error| SettingsError::JsonCodecFailed(error.to_string()))?;
        match Self::KEY {
            Some(key) => {
                map.insert(key.to_string(), encoded);
                Ok(())
            }
            None => {
                let Some(obj) = encoded.as_object() else {
                    return Err(SettingsError::RootNotObject);
                };
                for key in Self::ROOT_KEYS {
                    if let Some(value) = obj.get(*key) {
                        map.insert((*key).to_string(), value.clone());
                    }
                }
                Ok(())
            }
        }
    }

    fn from_ron(source: &str) -> Self {
        let mut section = Self::default();
        if let Ok(fields) = RawRonFields::try_from(source) {
            let _ = section.apply_ron(&fields.0);
        }
        section
    }

    fn ensure_in(world: &mut World) -> Entity {
        if let Some(entity) = world
            .query_filtered::<Entity, With<Self>>()
            .iter(world)
            .next()
        {
            return entity;
        }
        let store = world
            .query_filtered::<Entity, With<SettingsStore>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| world.spawn((Name::new("Settings"), SettingsStore)).id());
        world.entity_mut(store).insert(Self::default());
        store
    }

    fn set_in(self, world: &mut World) -> Entity {
        if let Some(entity) = world
            .query_filtered::<Entity, With<Self>>()
            .iter(world)
            .next()
        {
            if let Some(mut current) = world.get_mut::<Self>(entity)
                && *current != self
            {
                *current = self;
            }
            return entity;
        }
        let store = world
            .query_filtered::<Entity, With<SettingsStore>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| world.spawn((Name::new("Settings"), SettingsStore)).id());
        world.entity_mut(store).insert(self);
        store
    }

    fn get_in(world: &mut World) -> Option<&Self> {
        let entity = world
            .query_filtered::<Entity, With<Self>>()
            .iter(world)
            .next()?;
        world.get::<Self>(entity)
    }

    fn get_mut_in(world: &mut World) -> Option<Mut<'_, Self>> {
        let entity = world
            .query_filtered::<Entity, With<Self>>()
            .iter(world)
            .next()?;
        world.get_mut::<Self>(entity)
    }
}

type SeedFromManifestsFn =
    fn(&mut Map<String, Value>, &[&FeatureManifest]) -> Result<(), SettingsError>;
type ApplyRonToMapFn =
    fn(&mut Map<String, Value>, &BTreeMap<String, String>) -> Result<(), SettingsError>;
type SparseRonEntriesFn =
    fn(&Map<String, Value>, &Map<String, Value>) -> Result<Vec<(String, String)>, SettingsError>;

#[derive(Clone, Copy)]
pub struct SettingsSectionDescriptor {
    pub type_id: TypeId,
    pub key: Option<&'static str>,
    pub root_keys: &'static [&'static str],
    pub write_default: fn(&mut Map<String, Value>) -> Result<(), SettingsError>,
    pub seed_from_manifests: SeedFromManifestsFn,
    pub apply_ron_to_map: ApplyRonToMapFn,
    pub sync_from_map: fn(&mut World, &Map<String, Value>) -> Result<(), SettingsError>,
    pub snapshot_into_map: fn(&mut World, &mut Map<String, Value>) -> Result<bool, SettingsError>,
    pub validate_and_normalize: fn(&mut Map<String, Value>, &str) -> Result<(), SettingsError>,
    pub sparse_ron_entries: SparseRonEntriesFn,
    pub needs_migration: fn(&BTreeMap<String, String>) -> bool,
    pub is_restricted_path: fn(&str) -> bool,
    pub restricted_update: fn(&Map<String, Value>, &Map<String, Value>) -> bool,
}

impl<T: SettingsSection> From<PhantomData<T>> for SettingsSectionDescriptor {
    fn from(_: PhantomData<T>) -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            key: T::KEY,
            root_keys: T::ROOT_KEYS,
            write_default: |map| T::default().write_to_map(map),
            seed_from_manifests: |map, manifests| {
                let mut section = T::read_from_map(map)?;
                section.seed_from_manifests(manifests);
                section.write_to_map(map)
            },
            apply_ron_to_map: |map, raw_fields| {
                let mut section = T::read_from_map(map)?;
                section.apply_ron(raw_fields)?;
                section.write_to_map(map)
            },
            sync_from_map: |world, map| {
                T::read_from_map(map)?.set_in(world);
                Ok(())
            },
            snapshot_into_map: |world, map| {
                let Some(section) = T::get_in(world) else {
                    return Ok(false);
                };
                let mut fresh = Map::new();
                section.write_to_map(&mut fresh)?;
                let mut changed = false;
                for (key, value) in fresh {
                    if map.get(&key) != Some(&value) {
                        map.insert(key, value);
                        changed = true;
                    }
                }
                Ok(changed)
            },
            validate_and_normalize: |map, path| {
                let mut section = T::read_from_map(map)?;
                section.validate_update(path)?;
                section.normalize();
                section.write_to_map(map)
            },
            sparse_ron_entries: |cur_map, def_map| {
                let cur = T::read_from_map(cur_map)?;
                let def = T::read_from_map(def_map)?;
                cur.sparse_ron_entries(&def)
            },
            needs_migration: T::needs_migration,
            is_restricted_path: T::is_restricted_agent_path,
            restricted_update: |before, after| {
                let Ok(before) = T::read_from_map(before) else {
                    return false;
                };
                let Ok(after) = T::read_from_map(after) else {
                    return false;
                };
                before.restricted_agent_update(&after)
            },
        }
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SettingsLoadSet;

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct SettingsSaveRequest;

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct SettingsReloaded;

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct SettingsDocument {
    pub values: Map<String, Value>,
    pub extra_ron: BTreeMap<String, String>,
    pub pending_push: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DefaultShell(pub String);

impl Default for DefaultShell {
    fn default() -> Self {
        Self("/bin/zsh".to_string())
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct MonospaceFont {
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
}

#[derive(Component, Default, Clone)]
pub struct SettingsRegistry {
    pub entries: Vec<SettingsSectionDescriptor>,
}

pub struct SettingsSectionPlugin<T: SettingsSection>(PhantomData<fn() -> T>);

impl<T: SettingsSection> Default for SettingsSectionPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: SettingsSection> Plugin for SettingsSectionPlugin<T> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        T::ensure_in(app.world_mut());
        let world = app.world_mut();
        let descriptor = SettingsSectionDescriptor::from(PhantomData::<T>);
        let entity = world
            .query_filtered::<Entity, With<SettingsRegistry>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| {
                let store = world
                    .query_filtered::<Entity, With<SettingsStore>>()
                    .iter(world)
                    .next()
                    .unwrap_or_else(|| world.spawn((Name::new("Settings"), SettingsStore)).id());
                world.entity_mut(store).insert(SettingsRegistry::default());
                store
            });
        if let Some(mut registry) = world.get_mut::<SettingsRegistry>(entity)
            && !registry
                .entries
                .iter()
                .any(|entry| entry.type_id == descriptor.type_id)
        {
            registry.entries.push(descriptor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Component)]
    #[serde(default)]
    struct SampleSection {
        title: String,
        limit: u32,
        items: Vec<String>,
    }

    impl Default for SampleSection {
        fn default() -> Self {
            Self {
                title: "default".to_string(),
                limit: 10,
                items: vec!["a".to_string()],
            }
        }
    }

    impl SettingsSection for SampleSection {
        const KEY: Option<&'static str> = Some("sample");
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Component)]
    #[serde(default)]
    struct RootSample {
        enabled: bool,
        channel: String,
    }

    impl Default for RootSample {
        fn default() -> Self {
            Self {
                enabled: true,
                channel: "stable".to_string(),
            }
        }
    }

    impl SettingsSection for RootSample {
        const KEY: Option<&'static str> = None;
        const ROOT_KEYS: &'static [&'static str] = &["enabled", "channel"];
    }

    #[test]
    fn raw_ron_fields_handles_unit_implicit_and_explicit_some() {
        assert!(RawRonFields::try_from("()").unwrap().0.is_empty());
        let parsed = RawRonFields::try_from(
            r#"(
                enabled: Some(false),
                channel: "preview",
                sample: Some((title: "custom")),
                ignored: None,
            )"#,
        )
        .unwrap();
        assert_eq!(parsed.0.get("enabled").map(String::as_str), Some("false"));
        assert_eq!(
            parsed.0.get("channel").map(String::as_str),
            Some("\"preview\"")
        );
        assert_eq!(
            parsed.0.get("sample").map(String::as_str),
            Some("(title: \"custom\")")
        );
        assert!(!parsed.0.contains_key("ignored"));
    }

    #[test]
    fn section_apply_ron_preserves_unmentioned_default_fields() {
        let mut section = SampleSection {
            title: "base".to_string(),
            limit: 42,
            items: vec!["x".to_string(), "y".to_string()],
        };
        let fields = RawRonFields::try_from(r#"(sample: (title: "override"))"#).unwrap();
        section.apply_ron(&fields.0).unwrap();
        assert_eq!(section.title, "override");
        assert_eq!(section.limit, 42);
        assert_eq!(section.items, vec!["x".to_string(), "y".to_string()]);
    }

    #[test]
    fn root_section_apply_and_sparse_ron_only_emit_changed_keys() {
        let defaults = RootSample::default();
        let mut current = defaults.clone();
        let fields = RawRonFields::try_from(r#"(channel: Some("preview"))"#).unwrap();
        current.apply_ron(&fields.0).unwrap();
        assert!(current.enabled);
        assert_eq!(current.channel, "preview");

        let entries = current.sparse_ron_entries(&defaults).unwrap();
        assert_eq!(
            entries,
            vec![("channel".to_string(), "\"preview\"".to_string())]
        );
    }

    #[test]
    fn settings_path_handles_nested_fields_and_arrays() {
        let mut document = SettingsDocument {
            values: serde_json::json!({
                "matrix": [[1, 2], [3, 4]],
                "nested": {"leaf": "a"}
            })
            .as_object()
            .cloned()
            .unwrap(),
            ..Default::default()
        };
        let path = SettingsPath::try_from("matrix[0][1]").unwrap();
        document = SettingsDocument::try_from((&path, &document, serde_json::json!(99))).unwrap();
        assert_eq!(document.values["matrix"][0][1], serde_json::json!(99));
        let nested = SettingsPath::try_from("nested.leaf").unwrap();
        assert_eq!(
            nested.0,
            vec![
                SettingsPathStep::Field("nested".to_string()),
                SettingsPathStep::Field("leaf".to_string()),
            ]
        );
        assert!(SettingsPath::try_from("").is_err());
        assert!(SettingsPath::try_from("foo[").is_err());
        assert!(SettingsPath::try_from("a[0]extra").is_err());
    }

    #[test]
    fn section_plugin_registers_once_and_syncs_world_resource() {
        let mut app = App::new();
        app.add_plugins((
            SettingsSectionPlugin::<SampleSection>::default(),
            SettingsSectionPlugin::<SampleSection>::default(),
            SettingsSectionPlugin::<RootSample>::default(),
        ));
        let registry = app
            .world_mut()
            .query::<&SettingsRegistry>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(registry.entries.len(), 2);

        let mut map = Map::new();
        for entry in &registry.entries {
            (entry.write_default)(&mut map).unwrap();
        }
        let fields = RawRonFields::try_from(r#"(sample: (limit: 77), enabled: false)"#).unwrap();
        for entry in &registry.entries {
            (entry.apply_ron_to_map)(&mut map, &fields.0).unwrap();
            (entry.sync_from_map)(app.world_mut(), &map).unwrap();
        }
        assert_eq!(SampleSection::get_in(app.world_mut()).unwrap().limit, 77);
        assert!(!RootSample::get_in(app.world_mut()).unwrap().enabled);
    }
}
