use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_manifest::manifest::FeatureManifest;

use crate::{FlagPlugin, FlagSet, Index, ManifestFlagDefinition, RegisterFlagRequest, State};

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
pub struct GatedSurface {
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
                    GatedSurface {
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
                    GatedSurface {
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
    index: Option<Res<Index>>,
    states: Query<&State>,
    mut surfaces: Query<&mut GatedSurface>,
    mut manifests: Query<(&FeatureManifest, &mut ManifestCapabilityGate)>,
) {
    let is_enabled = |key: &str| {
        index
            .as_deref()
            .and_then(|index| index.0.get(key).copied())
            .and_then(|entity| states.get(entity).ok())
            .is_some_and(|state| state.enabled)
    };
    for mut surface in &mut surfaces {
        let own_enabled = is_enabled(&surface.flag_key);
        let parent_enabled = surface.parent_flag_key.as_deref().is_none_or(&is_enabled);
        let next = own_enabled && parent_enabled;
        if surface.enabled != next {
            surface.enabled = next;
        }
    }
    for (manifest, mut gate) in &mut manifests {
        let next = manifest.flag.as_deref().is_none_or(&is_enabled);
        if gate.enabled != next {
            gate.enabled = next;
        }
    }
}
