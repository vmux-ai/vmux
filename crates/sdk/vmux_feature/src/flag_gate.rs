use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::{Deserialize, Serialize};
use vmux_flag::{
    FlagDefinition, FlagKey, FlagKind, FlagPlugin, FlagSet, FlagValue, Flags, RegisterFlagRequest,
};

use crate::flag::{Class, Declaration, Value};
use crate::manifest::FeatureManifest;

#[cfg(test)]
mod tests;

#[vmux_ecs::system_set]
pub enum ManifestFlagGateSet {
    Register,
    Sync,
}

pub struct ManifestFlagGatePlugin;

impl Plugin for ManifestFlagGatePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ManifestGateIndex>()
            .configure_sets(
                Update,
                ManifestFlagGateSet::Register.before(FlagSet::Register),
            )
            .configure_sets(Update, ManifestFlagGateSet::Sync.after(FlagSet::Evaluate))
            .add_systems(
                Update,
                register_manifest_flags.in_set(ManifestFlagGateSet::Register),
            )
            .add_systems(
                Update,
                ApplyDeferred
                    .after(ManifestFlagGateSet::Register)
                    .before(FlagSet::Register),
            )
            .add_systems(
                Update,
                sync_capability_gates.in_set(ManifestFlagGateSet::Sync),
            );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<FlagPlugin>(),
            "ManifestFlagGatePlugin requires FlagPlugin"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GatedSurfaceKind {
    Feature,
    Page,
    Command,
    Tool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FlagGatedSurface {
    pub manifest: Entity,
    pub kind: GatedSurfaceKind,
    pub target: String,
    pub flag_key: String,
    pub parent_flag_key: Option<String>,
    pub enabled: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManifestCapabilityGate {
    pub enabled: bool,
}

#[derive(Component)]
struct ManifestFlagsSynced;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ManifestGateIndex {
    pub surfaces: BTreeMap<(GatedSurfaceKind, String), Entity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFlagDefinition(pub FlagDefinition);

impl From<&Declaration> for ManifestFlagDefinition {
    fn from(declaration: &Declaration) -> Self {
        let kind = match declaration.class {
            Class::Operational => FlagKind::KillSwitch,
            Class::Release => FlagKind::Release,
            Class::Experiment => FlagKind::Experiment,
            Class::Config => FlagKind::Dev,
        };
        let default = match &declaration.default {
            Value::Boolean(value) => FlagValue::Bool(*value),
            Value::Integer(value) => FlagValue::Int(*value),
            Value::String(value) => FlagValue::String(value.clone()),
            Value::Float(value) => FlagValue::String(value.to_string()),
            Value::Json(value) => FlagValue::String(value.to_string()),
        };
        Self(FlagDefinition {
            key: FlagKey::from(declaration.key.as_str()),
            kind,
            default,
            owner: declaration.owner.clone(),
            description: declaration.description.clone(),
            requires: declaration.requires.clone(),
        })
    }
}

impl From<ManifestFlagDefinition> for RegisterFlagRequest {
    fn from(value: ManifestFlagDefinition) -> Self {
        Self::from(value.0)
    }
}

#[derive(SystemParam)]
pub struct ManifestGates<'w, 's> {
    index: Option<Res<'w, ManifestGateIndex>>,
    surfaces: Query<'w, 's, &'static FlagGatedSurface>,
}

impl ManifestGates<'_, '_> {
    pub fn is_feature_enabled(&self, feature: &str) -> bool {
        self.is_surface_enabled(GatedSurfaceKind::Feature, feature)
    }

    pub fn is_page_enabled(&self, url: &str) -> bool {
        self.is_surface_enabled(GatedSurfaceKind::Page, url)
    }

    pub fn is_command_enabled(&self, id: &str) -> bool {
        self.is_surface_enabled(GatedSurfaceKind::Command, id)
    }

    pub fn is_tool_enabled(&self, name: &str) -> bool {
        self.is_surface_enabled(GatedSurfaceKind::Tool, name)
    }

    pub fn is_surface_enabled(&self, kind: GatedSurfaceKind, target: &str) -> bool {
        self.surface(kind, target)
            .is_none_or(|surface| surface.enabled)
    }

    pub fn surface(&self, kind: GatedSurfaceKind, target: &str) -> Option<&FlagGatedSurface> {
        let entity = self
            .index
            .as_ref()?
            .surfaces
            .get(&(kind, target.to_string()))
            .copied()?;
        self.surfaces.get(entity).ok()
    }
}

fn register_manifest_flags(
    manifests: Query<(Entity, Option<&Name>, &FeatureManifest), Without<ManifestFlagsSynced>>,
    mut requests: MessageWriter<RegisterFlagRequest>,
    mut index: ResMut<ManifestGateIndex>,
    mut commands: Commands,
) {
    for (entity, entity_name, manifest) in &manifests {
        commands.entity(entity).insert((
            ManifestFlagsSynced,
            ManifestCapabilityGate {
                enabled: manifest.flag.is_none(),
            },
        ));
        for declaration in &manifest.flags {
            let converted = ManifestFlagDefinition::from(declaration);
            requests.write(RegisterFlagRequest::from(converted));
        }
        let root_flag = manifest.flag.as_deref();
        if let Some(root_key) = root_flag {
            let target = if !manifest.name.is_empty() {
                manifest.name.clone()
            } else if let Some(metadata) = &manifest.metadata {
                metadata.id.clone()
            } else if let Some(name) = entity_name {
                name.as_str().to_string()
            } else {
                format!("{entity:?}")
            };
            let surface_entity = commands
                .spawn((
                    ChildOf(entity),
                    FlagGatedSurface {
                        manifest: entity,
                        kind: GatedSurfaceKind::Feature,
                        target: target.clone(),
                        flag_key: root_key.to_string(),
                        parent_flag_key: None,
                        enabled: false,
                    },
                ))
                .id();
            index
                .surfaces
                .insert((GatedSurfaceKind::Feature, target), surface_entity);
        }
        let surfaces = manifest
            .pages
            .iter()
            .map(|page| {
                (
                    GatedSurfaceKind::Page,
                    page.url.as_str(),
                    page.flag.as_deref(),
                )
            })
            .chain(manifest.commands.iter().map(|command| {
                (
                    GatedSurfaceKind::Command,
                    command.id.as_str(),
                    command.flag.as_deref(),
                )
            }))
            .chain(manifest.tools.iter().map(|tool| {
                (
                    GatedSurfaceKind::Tool,
                    tool.name.as_str(),
                    tool.flag.as_deref(),
                )
            }));
        for (kind, target, own_flag) in surfaces {
            let Some((flag_key, parent_flag_key)) = (match (own_flag, root_flag) {
                (Some(own), Some(root)) if own != root => {
                    Some((own.to_string(), Some(root.to_string())))
                }
                (Some(own), _) => Some((own.to_string(), None)),
                (None, Some(root)) => Some((root.to_string(), None)),
                (None, None) => None,
            }) else {
                continue;
            };
            let surface_entity = commands
                .spawn((
                    ChildOf(entity),
                    FlagGatedSurface {
                        manifest: entity,
                        kind,
                        target: target.to_string(),
                        flag_key,
                        parent_flag_key,
                        enabled: false,
                    },
                ))
                .id();
            index
                .surfaces
                .insert((kind, target.to_string()), surface_entity);
        }
    }
}

fn sync_capability_gates(
    flags: Flags,
    mut surfaces: Query<&mut FlagGatedSurface>,
    mut manifests: Query<(&FeatureManifest, &mut ManifestCapabilityGate)>,
) {
    for mut surface in &mut surfaces {
        let own_enabled = flags.enabled(&surface.flag_key);
        let parent_enabled = surface
            .parent_flag_key
            .as_deref()
            .is_none_or(|parent| flags.enabled(parent));
        let next = own_enabled && parent_enabled;
        if surface.enabled != next {
            surface.enabled = next;
        }
    }
    for (manifest, mut gate) in &mut manifests {
        let next = manifest
            .flag
            .as_deref()
            .is_none_or(|key| flags.enabled(key));
        if gate.enabled != next {
            gate.enabled = next;
        }
    }
}
