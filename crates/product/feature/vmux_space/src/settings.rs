use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};
use vmux_ecs::event::{ProjectRow, ProjectRowKind};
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

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SpaceProject {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<String>,
    #[serde(default, skip_serializing)]
    parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl SpaceProject {
    pub(crate) fn from_parts(
        id: String,
        path: String,
        checkout: Option<String>,
        label: Option<String>,
    ) -> Self {
        Self {
            id,
            path,
            checkout,
            parent: None,
            label,
        }
    }

    pub fn identity(&self) -> &str {
        if self.id.is_empty() {
            &self.path
        } else {
            &self.id
        }
    }

    pub fn at(path: impl Into<String>) -> Self {
        Self {
            id: String::new(),
            path: path.into(),
            checkout: None,
            parent: None,
            label: None,
        }
    }

    pub fn checked_out(path: impl Into<String>, checkout: impl Into<String>) -> Self {
        let path = path.into();
        let checkout = checkout.into();
        Self {
            id: String::new(),
            checkout: (checkout != path).then_some(checkout),
            path,
            parent: None,
            label: None,
        }
    }

    pub fn in_use(&self) -> &str {
        self.checkout.as_deref().unwrap_or(self.path.as_str())
    }

    #[cfg(test)]
    pub(super) fn legacy_child(path: impl Into<String>, parent: impl Into<String>) -> Self {
        Self {
            parent: Some(parent.into()),
            ..Self::at(path)
        }
    }

    pub fn display_label(&self) -> &str {
        if let Some(label) = self.label.as_deref() {
            return label;
        }
        let trimmed = self.path.trim_end_matches('/');
        match trimmed.rsplit('/').next() {
            Some(name) if !name.is_empty() => name,
            _ => self.path.as_str(),
        }
    }

    pub fn find_in<'a>(
        spaces: &'a BTreeMap<String, SpaceOverrides>,
        projects: &'a [SpaceProject],
        path: &str,
    ) -> Option<&'a SpaceProject> {
        projects
            .iter()
            .chain(spaces.values().flat_map(|s| &s.projects))
            .find(|p| p.path == path || p.in_use() == path || p.id == path)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct SpaceOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    #[serde(default)]
    pub startup_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<SpaceProject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_project: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offline_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceKey(pub String);

impl SpaceKey {
    pub fn normalized(&self) -> String {
        self.0
            .chars()
            .map(|c| if c == '/' { '-' } else { c })
            .collect::<String>()
            .to_lowercase()
    }

    pub fn find_in<'a>(
        &self,
        spaces: &'a BTreeMap<String, SpaceOverrides>,
    ) -> Option<&'a SpaceOverrides> {
        spaces.get(&self.0).or_else(|| {
            let target = self.normalized();
            spaces
                .iter()
                .find(|(k, _)| Self((*k).clone()).normalized() == target)
                .map(|(_, v)| v)
        })
    }

    pub fn find_key(&self, spaces: &BTreeMap<String, SpaceOverrides>) -> Option<String> {
        let target = self.normalized();
        spaces
            .keys()
            .find(|k| Self((*k).clone()).normalized() == target)
            .cloned()
    }

    pub fn resolve_startup_url(
        &self,
        spaces: &BTreeMap<String, SpaceOverrides>,
        global_url: &str,
        default_url: &str,
    ) -> String {
        let per_space = self
            .find_in(spaces)
            .and_then(|o| o.startup_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let chosen = per_space.unwrap_or_else(|| global_url.trim());
        if chosen.is_empty() || ["vmux://sessions/", "vmux://sessions"].contains(&chosen) {
            default_url.to_string()
        } else {
            chosen.to_string()
        }
    }
}

impl SpaceOverrides {
    pub fn normalize(&mut self) {
        if let Some(legacy) = self.startup_dir.take()
            && !legacy.trim().is_empty()
            && !self.projects.iter().any(|p| p.path == legacy)
        {
            self.projects.push(SpaceProject::at(legacy.clone()));
            if self.active_project.is_none() {
                self.active_project = Some(legacy);
            }
        }
        let mut roots = Vec::new();
        let mut nested = Vec::new();
        for project in std::mem::take(&mut self.projects) {
            match project.parent.is_some() {
                true => nested.push(project),
                false => roots.push(project),
            }
        }
        for project in nested {
            let Some(root) = project.parent.clone() else {
                continue;
            };
            match roots.iter_mut().find(|held| held.path == root) {
                Some(held) => {
                    if held.checkout.is_none() {
                        held.checkout = Some(project.path);
                    }
                }
                None => roots.push(SpaceProject::checked_out(root, project.path)),
            }
        }
        self.projects = roots;
    }

    pub fn project_rows(&self) -> Vec<ProjectRow> {
        let active = self.active_dir();
        let mut rows = Vec::with_capacity(self.projects.len());
        for project in &self.projects {
            let in_use = project.in_use();
            if rows.iter().any(|row: &ProjectRow| row.path == in_use) {
                continue;
            }
            rows.push(ProjectRow {
                path: in_use.to_string(),
                identity: project.identity().to_string(),
                label: project.display_label().to_string(),
                display_path: project.path.clone(),
                depth: 0,
                is_active: active == Some(in_use),
                is_worktree: project.checkout.is_some(),
                missing: !std::path::Path::new(in_use).is_dir(),
                branch: String::new(),
                kind: ProjectRowKind::Project,
                expanded: false,
            });
        }
        rows
    }

    pub fn active_dir(&self) -> Option<&str> {
        if let Some(active) = self.active_project.as_deref()
            && self.projects.iter().any(|held| held.in_use() == active)
        {
            return Some(active);
        }
        self.projects
            .first()
            .map(SpaceProject::in_use)
            .or(self.startup_dir.as_deref())
    }

    pub fn forget_project(&mut self, path: &str) -> bool {
        let Some(at) = self
            .projects
            .iter()
            .position(|p| p.in_use() == path || p.path == path)
        else {
            return false;
        };
        let removed = self.projects.remove(at);
        if self
            .active_project
            .as_deref()
            .is_some_and(|a| a == removed.in_use() || a == removed.path)
        {
            self.active_project = self.projects.first().map(|p| p.in_use().to_string());
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirSource {
    Tab,
    Space,
    Global,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupDir {
    pub path: PathBuf,
    pub source: DirSource,
}

impl StartupDir {
    pub fn resolve(
        spaces: &BTreeMap<String, SpaceOverrides>,
        global_startup_dir: Option<&str>,
        space_id: &str,
        tab_dir: Option<&str>,
    ) -> Option<Self> {
        if let Some(path) = Self::existing(tab_dir) {
            return Some(Self {
                path,
                source: DirSource::Tab,
            });
        }
        if let Some(space) = SpaceKey(space_id.to_string()).find_in(spaces)
            && let Some(path) = Self::resolve_space(space)
        {
            return Some(Self {
                path,
                source: DirSource::Space,
            });
        }
        if let Some(path) = Self::existing(global_startup_dir) {
            return Some(Self {
                path,
                source: DirSource::Global,
            });
        }
        None
    }

    pub fn workspace_dir(
        spaces: &BTreeMap<String, SpaceOverrides>,
        global_startup_dir: Option<&str>,
        space_id: &str,
        tab_dir: Option<&str>,
    ) -> Result<Option<PathBuf>, String> {
        match tab_dir {
            Some(tab_dir) => Self::from_tab(tab_dir).map(|dir| Some(dir.path)),
            None => {
                Ok(Self::resolve(spaces, global_startup_dir, space_id, None).map(|dir| dir.path))
            }
        }
    }

    fn resolve_space(space: &SpaceOverrides) -> Option<PathBuf> {
        if let Some(active) = space.active_dir() {
            if let Some(path) = Self::existing(Some(active)) {
                return Some(path);
            }
            if let Some(project) = space
                .projects
                .iter()
                .find(|project| project.in_use() == active || project.path == active)
                && let Some(path) = Self::existing(Some(project.path.as_str()))
            {
                return Some(path);
            }
        }
        for project in &space.projects {
            if let Some(path) = Self::existing(Some(project.in_use()))
                .or_else(|| Self::existing(Some(project.path.as_str())))
            {
                return Some(path);
            }
        }
        Self::existing(space.startup_dir.as_deref())
    }

    pub fn from_tab(tab_dir: &str) -> Result<Self, String> {
        let trimmed = tab_dir.trim();
        if trimmed.is_empty() {
            return Err("tab workspace directory is empty".to_string());
        }
        let path = PathBuf::from(trimmed);
        if !path.is_absolute() {
            return Err(format!(
                "tab workspace directory is not absolute: {}",
                path.display()
            ));
        }
        let path = path
            .canonicalize()
            .map_err(|error| format!("invalid tab workspace directory: {error}"))?;
        if !path.is_dir() {
            return Err(format!(
                "tab workspace path is not a directory: {}",
                path.display()
            ));
        }
        Ok(Self {
            path,
            source: DirSource::Tab,
        })
    }

    fn existing(dir: Option<&str>) -> Option<PathBuf> {
        let trimmed = dir.map(str::trim).filter(|s| !s.is_empty())?;
        let path = PathBuf::from(trimmed);
        if path.is_dir() { Some(path) } else { None }
    }
}
