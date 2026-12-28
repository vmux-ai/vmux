use std::collections::{BTreeMap, BTreeSet};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{ScheduleLabel, Schedules};
use semver::{Version, VersionReq};

use crate::manifest::FeatureManifest;
use crate::metadata::Metadata;

#[derive(Default)]
pub struct CompositionPlugin(pub Profile);

impl Plugin for CompositionPlugin {
    fn build(&self, app: &mut App) {
        app.init_schedule(ValidationSchedule).add_systems(
            ValidationSchedule,
            (
                validate_profile,
                validate_manifest_ids,
                validate_manifest_requirements,
                validate_acyclic,
            )
                .chain(),
        );
        app.world_mut()
            .spawn((Name::new("Application composition"), self.0.clone()));
        app.world_mut().spawn((
            Name::new("Composition validation"),
            ValidationError::default(),
        ));
    }

    fn finish(&self, app: &mut App) {
        let world = app.world_mut();
        world.run_schedule(ValidationSchedule);
        world.resource_mut::<Schedules>().remove(ValidationSchedule);
        let mut error = None;
        let entities: Vec<Entity> = world
            .query::<(Entity, &mut ValidationError)>()
            .iter_mut(world)
            .map(|(entity, mut state)| {
                if error.is_none() {
                    error = state.0.take();
                }
                entity
            })
            .collect();
        for entity in entities {
            world.despawn(entity);
        }
        if let Some(error) = error {
            panic!("invalid SDK composition: {error}");
        }
    }
}

#[derive(Clone, Debug, Component)]
pub struct Profile {
    pub target: String,
    pub capabilities: Vec<String>,
    pub permissions: Vec<String>,
}

impl Profile {
    pub fn new(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            capabilities: Vec::new(),
            permissions: Vec::new(),
        }
    }

    pub fn capability(mut self, capability: impl Into<String>) -> Self {
        self.capabilities.push(capability.into());
        self
    }

    pub fn permission(mut self, permission: impl Into<String>) -> Self {
        self.permissions.push(permission.into());
        self
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self::new("headless")
    }
}

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct ValidationSchedule;

#[derive(Component, Default)]
struct ValidationError(Option<String>);

fn validate_profile(profiles: Query<&Profile>, mut failed: Query<&mut ValidationError>) {
    let Some(mut failed) = failed.iter_mut().next() else {
        return;
    };
    if failed.0.is_some() {
        return;
    }
    let profile = profiles
        .single()
        .expect("one application composition profile is required");
    if let Err(error) = Metadata::identifier(&profile.target) {
        failed.0 = Some(error);
        return;
    }
    for values in [&profile.capabilities, &profile.permissions] {
        if values.len() > 256 {
            failed.0 = Some("composition profile exceeds metadata limits".into());
            return;
        }
        for value in values {
            if let Err(error) = Metadata::identifier(value) {
                failed.0 = Some(error);
                return;
            }
        }
    }
}

fn validate_manifest_ids(
    manifests: Query<&FeatureManifest>,
    mut failed: Query<&mut ValidationError>,
) {
    let Some(mut failed) = failed.iter_mut().next() else {
        return;
    };
    if failed.0.is_some() {
        return;
    }
    let mut seen = BTreeSet::<&str>::new();
    for manifest in &manifests {
        let Some(metadata) = &manifest.metadata else {
            continue;
        };
        if let Err(error) = metadata.validate() {
            failed.0 = Some(error);
            return;
        }
        if !seen.insert(metadata.id.as_str()) {
            failed.0 = Some(format!("duplicate feature {}", metadata.id));
            return;
        }
    }
}

fn validate_manifest_requirements(
    manifests: Query<&FeatureManifest>,
    profiles: Query<&Profile>,
    mut failed: Query<&mut ValidationError>,
) {
    let Some(mut failed) = failed.iter_mut().next() else {
        return;
    };
    if failed.0.is_some() {
        return;
    }
    let profile = profiles
        .single()
        .expect("one application composition profile is required");
    let sdk = Version::parse(env!("CARGO_PKG_VERSION")).expect("SDK has a package version");
    let mut by_id = BTreeMap::<&str, &Metadata>::new();
    for manifest in &manifests {
        if let Some(metadata) = &manifest.metadata {
            by_id.insert(metadata.id.as_str(), metadata);
        }
    }
    for (&id, &metadata) in &by_id {
        if let Some(required) = &metadata.sdk {
            match VersionReq::parse(required) {
                Ok(req) if !req.matches(&sdk) => {
                    failed.0 = Some(format!(
                        "feature {id} requires SDK {required}, running {sdk}"
                    ));
                    return;
                }
                Err(error) => {
                    failed.0 = Some(error.to_string());
                    return;
                }
                _ => {}
            }
        }
        if let Some(bevy) = &metadata.bevy
            && bevy != "0.20"
        {
            failed.0 = Some(format!("feature {id} requires Bevy {bevy}, running 0.20"));
            return;
        }
        if !metadata.targets.is_empty() && !metadata.targets.contains(&profile.target) {
            failed.0 = Some(format!(
                "feature {id} does not support target {}",
                profile.target
            ));
            return;
        }
        for dep in &metadata.dependencies {
            let Some(found) = by_id.get(dep.id.as_str()) else {
                failed.0 = Some(format!("feature {id} requires missing feature {}", dep.id));
                return;
            };
            let version = match Version::parse(&found.version) {
                Ok(version) => version,
                Err(error) => {
                    failed.0 = Some(error.to_string());
                    return;
                }
            };
            let req = match VersionReq::parse(&dep.version) {
                Ok(req) => req,
                Err(error) => {
                    failed.0 = Some(error.to_string());
                    return;
                }
            };
            if !req.matches(&version) {
                failed.0 = Some(format!(
                    "feature {id} requires {} {}, found {}",
                    dep.id, dep.version, found.version
                ));
                return;
            }
        }
        for capability in &metadata.capabilities {
            let provided = by_id
                .values()
                .any(|item| item.provides.iter().any(|value| value == capability));
            if !profile.capabilities.contains(capability) && !provided {
                failed.0 = Some(format!("feature {id} requires capability {capability}"));
                return;
            }
        }
        for permission in &metadata.permissions {
            if !profile.permissions.contains(permission) {
                failed.0 = Some(format!(
                    "feature {id} requires host policy permission {permission}"
                ));
                return;
            }
        }
    }
}

fn validate_acyclic(manifests: Query<&FeatureManifest>, mut failed: Query<&mut ValidationError>) {
    let Some(mut failed) = failed.iter_mut().next() else {
        return;
    };
    if failed.0.is_some() {
        return;
    }
    let mut by_id = BTreeMap::<&str, &Metadata>::new();
    for manifest in &manifests {
        if let Some(metadata) = &manifest.metadata {
            by_id.insert(metadata.id.as_str(), metadata);
        }
    }
    let mut ready = BTreeSet::new();
    while ready.len() < by_id.len() {
        let before = ready.len();
        for (&id, &metadata) in &by_id {
            if metadata
                .dependencies
                .iter()
                .all(|dependency| ready.contains(dependency.id.as_str()))
            {
                ready.insert(id);
            }
        }
        if before == ready.len() {
            if let Some(&id) = by_id.keys().find(|id| !ready.contains(**id)) {
                failed.0 = Some(format!("cyclic feature dependencies include {id}"));
            }
            break;
        }
    }
}
