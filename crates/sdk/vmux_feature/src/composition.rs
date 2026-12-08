use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{ScheduleLabel, Schedules};
use bevy_ecs::system::SystemParam;
use semver::{Version, VersionReq};

use crate::manifest::FeatureManifest;
use crate::metadata::Metadata;

#[derive(Default)]
pub struct CompositionPlugin(pub Profile);

impl Plugin for CompositionPlugin {
    fn build(&self, app: &mut App) {
        app.init_schedule(ValidationSchedule)
            .add_systems(ValidationSchedule, validate);
        app.world_mut()
            .spawn((Name::new("Application composition"), self.0.clone()));
    }

    fn finish(&self, app: &mut App) {
        app.world_mut().run_schedule(ValidationSchedule);
        app.world_mut()
            .resource_mut::<Schedules>()
            .remove(ValidationSchedule);
    }
}

#[derive(Clone, Debug, Component)]
pub struct Profile {
    target: String,
    capabilities: Vec<String>,
    permissions: Vec<String>,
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

pub struct ProfileOps<'a>(pub &'a Profile);

impl ProfileOps<'_> {
    pub fn target(&self) -> &str {
        &self.0.target
    }

    pub fn capabilities(&self) -> &[String] {
        &self.0.capabilities
    }

    pub fn permissions(&self) -> &[String] {
        &self.0.permissions
    }

    fn validate(&self) -> Result<(), String> {
        Metadata::identifier(&self.0.target)?;
        for values in [&self.0.capabilities, &self.0.permissions] {
            if values.len() > 256 {
                return Err("composition profile exceeds metadata limits".into());
            }
            for value in values {
                Metadata::identifier(value)?;
            }
        }
        Ok(())
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self::new("headless")
    }
}

#[derive(SystemParam)]
struct Features<'w, 's> {
    manifests: Query<'w, 's, &'static FeatureManifest>,
}

impl Features<'_, '_> {
    fn metadata(&self, id: &str) -> Option<&Metadata> {
        self.manifests
            .iter()
            .filter_map(|manifest| manifest.metadata.as_ref())
            .find(|metadata| metadata.id == id)
    }

    fn provides(&self, capability: &str) -> bool {
        self.manifests
            .iter()
            .filter_map(|manifest| manifest.metadata.as_ref())
            .any(|metadata| metadata.provides.iter().any(|value| value == capability))
    }

    fn acyclic(&self, ids: &std::collections::BTreeSet<&str>) -> Result<(), String> {
        let mut ready = std::collections::BTreeSet::new();
        while ready.len() < ids.len() {
            let before = ready.len();
            for id in ids {
                let metadata = self.metadata(id).expect("feature IDs are registered");
                if metadata
                    .dependencies
                    .iter()
                    .all(|dependency| ready.contains(dependency.id.as_str()))
                {
                    ready.insert(*id);
                }
            }
            if before == ready.len() {
                let id = ids.iter().find(|id| !ready.contains(**id)).unwrap();
                return Err(format!("cyclic feature dependencies include {id}"));
            }
        }
        Ok(())
    }

    fn check(&self, profile: &Profile) -> Result<(), String> {
        let sdk = Version::parse(env!("CARGO_PKG_VERSION")).expect("SDK has a package version");
        let mut ids = std::collections::BTreeSet::new();
        for manifest in &self.manifests {
            let Some(metadata) = &manifest.metadata else {
                continue;
            };
            metadata.validate()?;
            if !ids.insert(metadata.id.as_str()) {
                return Err(format!("duplicate feature {}", metadata.id));
            }
        }
        for id in &ids {
            let metadata = self.metadata(id).expect("feature IDs are registered");
            if let Some(required) = &metadata.sdk
                && !VersionReq::parse(required)
                    .map_err(|error| error.to_string())?
                    .matches(&sdk)
            {
                return Err(format!(
                    "feature {id} requires SDK {required}, running {sdk}"
                ));
            }
            if let Some(bevy) = &metadata.bevy
                && bevy != "0.20"
            {
                return Err(format!("feature {id} requires Bevy {bevy}, running 0.20"));
            }
            if !metadata.targets.is_empty() && !metadata.targets.contains(&profile.target) {
                return Err(format!(
                    "feature {id} does not support target {}",
                    profile.target
                ));
            }
            for dep in &metadata.dependencies {
                let Some(found) = self.metadata(&dep.id) else {
                    return Err(format!("feature {id} requires missing feature {}", dep.id));
                };
                let version = Version::parse(&found.version).map_err(|e| e.to_string())?;
                let req = VersionReq::parse(&dep.version).map_err(|e| e.to_string())?;
                if !req.matches(&version) {
                    return Err(format!(
                        "feature {id} requires {} {}, found {}",
                        dep.id, dep.version, found.version
                    ));
                }
            }
            for capability in &metadata.capabilities {
                if !profile.capabilities.contains(capability) && !self.provides(capability) {
                    return Err(format!("feature {id} requires capability {capability}"));
                }
            }
            for permission in &metadata.permissions {
                if !profile.permissions.contains(permission) {
                    return Err(format!(
                        "feature {id} requires host policy permission {permission}"
                    ));
                }
            }
        }
        self.acyclic(&ids)
    }
}

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct ValidationSchedule;

fn validate(features: Features, profiles: Query<&Profile>) {
    let profile = profiles
        .single()
        .expect("one application composition profile is required");
    ProfileOps(profile)
        .validate()
        .unwrap_or_else(|error| panic!("invalid SDK composition: {error}"));
    features
        .check(profile)
        .unwrap_or_else(|error| panic!("invalid SDK composition: {error}"));
}
