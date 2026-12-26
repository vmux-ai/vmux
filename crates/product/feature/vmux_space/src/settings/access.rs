use std::collections::HashSet;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::event::{ProjectRow, ProjectRowKind};

use super::{
    DirSource, GlobalStartupUrl, SpaceConfig, SpaceKey, SpaceOverrides, SpaceProject, StartupDir,
};

const KNOWN_PROJECT_LIMIT: usize = 50;

#[derive(Clone, Debug)]
pub struct SpaceProjectRecord {
    pub space_id: String,
    pub project: SpaceProject,
}

impl SpaceProjectRecord {
    pub fn remember_into(mut self, config: &mut SpaceConfig) -> bool {
        if let Some(known) =
            SpaceProject::find_in(&config.spaces, &config.projects, &self.project.path)
        {
            self.project.id.clone_from(&known.id);
            self.project.label.clone_from(&known.label);
        }
        if self.project.id.is_empty() {
            self.project.id = uuid::Uuid::new_v4().to_string();
        }
        let known = Self::remember_known(config, &self.project);
        let key = SpaceKey(self.space_id.clone())
            .find_key(&config.spaces)
            .unwrap_or_else(|| self.space_id.clone());
        let overrides = config.spaces.entry(key).or_default();
        let in_use = self.project.in_use().to_string();
        let mut folded = false;
        if self.project.checkout.is_some()
            && let Some(at) = overrides
                .projects
                .iter()
                .position(|held| held.path == in_use)
        {
            overrides.projects.remove(at);
            folded = true;
        }
        let listed = match overrides
            .projects
            .iter_mut()
            .find(|held| held.path == self.project.path)
        {
            Some(held) => {
                let moved = held.checkout != self.project.checkout;
                held.checkout = self.project.checkout.clone();
                held.id.clone_from(&self.project.id);
                held.label.clone_from(&self.project.label);
                moved
            }
            None => {
                overrides.projects.push(self.project);
                true
            }
        };
        let promoted = overrides.active_project.as_deref() != Some(in_use.as_str());
        if promoted {
            overrides.active_project = Some(in_use);
        }
        known || listed || promoted || folded
    }

    fn remember_known(config: &mut SpaceConfig, project: &SpaceProject) -> bool {
        match config.projects.iter().position(|p| p.path == project.path) {
            Some(0) => false,
            Some(at) => {
                let existing = config.projects.remove(at);
                config.projects.insert(0, existing);
                true
            }
            None => {
                config.projects.insert(0, project.clone());
                let mut removable = 0;
                let referenced: HashSet<&str> = config
                    .spaces
                    .values()
                    .flat_map(|space| space.projects.iter().map(|p| p.path.as_str()))
                    .collect();
                config.projects.retain(|project| {
                    if project.label.is_some() || referenced.contains(project.path.as_str()) {
                        return true;
                    }
                    removable += 1;
                    removable <= KNOWN_PROJECT_LIMIT
                });
                true
            }
        }
    }
}

#[derive(SystemParam)]
pub struct SpaceConfigRead<'w, 's> {
    pub config: Query<'w, 's, Ref<'static, SpaceConfig>>,
    pub settings_document: Option<Res<'w, vmux_feature::settings::SettingsDocument>>,
    pub global_url: Option<Res<'w, GlobalStartupUrl>>,
}

impl SpaceConfigRead<'_, '_> {
    pub fn global_startup_dir(
        document: Option<&vmux_feature::settings::SettingsDocument>,
    ) -> Option<&str> {
        document
            .and_then(|doc| doc.values.get("terminal"))
            .and_then(|terminal| terminal.get("startup_dir"))
            .and_then(serde_json::Value::as_str)
    }

    pub fn is_changed(&self) -> bool {
        self.config.iter().next().is_some_and(|c| c.is_changed())
            || self
                .settings_document
                .as_ref()
                .is_some_and(|d| d.is_changed())
            || self.global_url.as_ref().is_some_and(|u| u.is_changed())
    }

    pub fn space(&self, space_id: &str) -> Option<&SpaceOverrides> {
        let config = self.config.iter().next().map(Ref::into_inner)?;
        SpaceKey(space_id.to_string()).find_in(&config.spaces)
    }

    pub fn startup_url(&self, space_id: &str, default_url: &str) -> String {
        let global = self
            .global_url
            .as_deref()
            .map(|u| u.0.as_str())
            .unwrap_or_default();
        match self.config.iter().next() {
            Some(config) => SpaceKey(space_id.to_string()).resolve_startup_url(
                &config.spaces,
                global,
                default_url,
            ),
            None => {
                let chosen = global.trim();
                if chosen.is_empty() || ["vmux://sessions/", "vmux://sessions"].contains(&chosen) {
                    default_url.to_string()
                } else {
                    chosen.to_string()
                }
            }
        }
    }

    pub fn startup_dir(&self, space_id: &str) -> Option<PathBuf> {
        let global = Self::global_startup_dir(self.settings_document.as_deref());
        let empty = std::collections::BTreeMap::new();
        let config = self.config.iter().next().map(Ref::into_inner);
        let spaces = config.map_or(&empty, |c| &c.spaces);
        StartupDir::resolve(spaces, global, space_id, None).map(|dir| dir.path)
    }

    pub fn startup_dir_source(&self, space_id: &str, tab_dir: Option<&str>) -> Option<DirSource> {
        let global = Self::global_startup_dir(self.settings_document.as_deref());
        let empty = std::collections::BTreeMap::new();
        let config = self.config.iter().next().map(Ref::into_inner);
        let spaces = config.map_or(&empty, |c| &c.spaces);
        StartupDir::resolve(spaces, global, space_id, tab_dir).map(|dir| dir.source)
    }

    pub fn workspace_dir(
        &self,
        space_id: &str,
        tab_dir: Option<&str>,
    ) -> Result<Option<PathBuf>, String> {
        let global = Self::global_startup_dir(self.settings_document.as_deref());
        let empty = std::collections::BTreeMap::new();
        let config = self.config.iter().next().map(Ref::into_inner);
        let spaces = config.map_or(&empty, |c| &c.spaces);
        StartupDir::workspace_dir(spaces, global, space_id, tab_dir).map_err(|e| e.to_string())
    }

    pub fn project(&self, path: &str) -> Option<&SpaceProject> {
        let config = self.config.iter().next().map(Ref::into_inner)?;
        SpaceProject::find_in(&config.spaces, &config.projects, path)
    }

    pub fn project_rows(&self, space_id: &str) -> Vec<ProjectRow> {
        let Some(config) = self.config.iter().next() else {
            return Vec::new();
        };
        let mut rows = SpaceKey(space_id.to_string())
            .find_in(&config.spaces)
            .map(SpaceOverrides::project_rows)
            .unwrap_or_default();
        for project in &config.projects {
            let in_use = project.in_use();
            if rows.iter().any(|row| row.path == in_use) {
                continue;
            }
            rows.push(ProjectRow {
                path: in_use.to_string(),
                identity: project.identity().to_string(),
                label: project.display_label().to_string(),
                display_path: project.path.clone(),
                depth: 0,
                is_active: false,
                is_worktree: project.checkout.is_some(),
                missing: !std::path::Path::new(in_use).is_dir(),
                branch: String::new(),
                kind: ProjectRowKind::Project,
                expanded: false,
            });
        }
        rows
    }
}
