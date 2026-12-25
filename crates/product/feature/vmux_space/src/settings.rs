use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};
use vmux_feature::settings::SettingsSection;

pub use access::{SpaceConfigRead, SpaceConfigWrite, SpaceProjectRecord};
pub use policy::{
    ActivateSpaceProject, AssociateKnownProject, ForgetSpaceProject, KnownProject,
    KnownProjectCheckout, KnownProjectId, KnownProjectLabel, KnownProjectOrder, KnownProjectPath,
    RememberSpaceProject, RenameKnownProject, SpaceActiveProject, SpaceBindingCheckout,
    SpaceBindingOrder, SpaceBindingProject, SpaceBindingTarget, SpaceProjectBinding, SpaceSetting,
    SpaceSettingKey, SpaceSettings, SpaceSettingsPolicyPlugin, SpaceSettingsPolicySet,
    SpaceStartupUrl,
};
pub use vmux_ecs::GlobalStartupUrl;
pub use vmux_ecs::space::{DirSource, SpaceKey, SpaceOverrides, SpaceProject, StartupDir};

mod access;
mod policy;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, Resource)]
#[serde(default)]
pub struct SpaceConfig {
    pub spaces: BTreeMap<String, SpaceOverrides>,
    pub projects: Vec<SpaceProject>,
}

impl SettingsSection for SpaceConfig {
    const KEY: Option<&'static str> = None;
    const ROOT_KEYS: &'static [&'static str] = &["spaces", "projects"];

    fn normalize(&mut self) {
        for overrides in self.spaces.values_mut() {
            overrides.normalize();
        }
        let mut canonical = BTreeMap::<String, SpaceProject>::new();
        for project in self
            .projects
            .iter()
            .chain(self.spaces.values().flat_map(|space| &space.projects))
        {
            let held = canonical
                .entry(project.path.clone())
                .or_insert_with(|| project.clone());
            if held.id.is_empty() && !project.id.is_empty() {
                held.id.clone_from(&project.id);
            }
            if held.label.is_none() {
                held.label.clone_from(&project.label);
            }
        }
        for held in canonical.values_mut() {
            if held.id.is_empty() {
                held.id = uuid::Uuid::new_v4().to_string();
            }
        }
        for project in self.projects.iter_mut().chain(
            self.spaces
                .values_mut()
                .flat_map(|space| &mut space.projects),
        ) {
            if let Some(held) = canonical.get(&project.path) {
                project.id.clone_from(&held.id);
                project.label.clone_from(&held.label);
            }
        }
        for project in canonical.into_values() {
            if !self.projects.iter().any(|held| held.id == project.id) {
                self.projects.push(project);
            }
        }
    }

    fn apply_ron(
        &mut self,
        raw_fields: &BTreeMap<String, String>,
    ) -> Result<(), vmux_feature::settings::SettingsError> {
        let options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        if let Some(raw_spaces) = raw_fields.get("spaces") {
            self.spaces = options.from_str(raw_spaces).map_err(|error| {
                vmux_feature::settings::SettingsError::InvalidRon {
                    section: "'spaces'".to_string(),
                    detail: error.to_string(),
                }
            })?;
        }
        if let Some(raw_projects) = raw_fields.get("projects") {
            self.projects = options.from_str(raw_projects).map_err(|error| {
                vmux_feature::settings::SettingsError::InvalidRon {
                    section: "'projects'".to_string(),
                    detail: error.to_string(),
                }
            })?;
        }
        self.normalize();
        Ok(())
    }

    fn needs_migration(raw_fields: &BTreeMap<String, String>) -> bool {
        let options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        if let Some(raw_projects) = raw_fields.get("projects")
            && let Ok(projects) = options.from_str::<Vec<SpaceProject>>(raw_projects)
            && projects.iter().any(|project| project.id.is_empty())
        {
            return true;
        }
        if let Some(raw_spaces) = raw_fields.get("spaces")
            && let Ok(spaces) = options.from_str::<BTreeMap<String, SpaceOverrides>>(raw_spaces)
        {
            for space in spaces.values() {
                if space.startup_dir.is_some()
                    || space.projects.iter().any(|project| project.id.is_empty())
                {
                    return true;
                }
            }
        }
        false
    }

    fn is_restricted_agent_path(path: &str) -> bool {
        path == "spaces" || (path.starts_with("spaces.") && path.ends_with(".offline_only"))
    }

    fn restricted_agent_update(&self, after: &Self) -> bool {
        after.spaces.iter().any(|(id, space)| {
            self.spaces
                .get(id)
                .is_some_and(|old| old.offline_only != space.offline_only)
        }) || self
            .spaces
            .iter()
            .any(|(id, old)| old.offline_only && !after.spaces.contains_key(id))
    }
}
