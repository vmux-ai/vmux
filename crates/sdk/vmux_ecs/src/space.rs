use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde::{Deserialize, Serialize};

use crate::GlobalStartupDir;
#[cfg(feature = "contracts")]
use crate::event::{ProjectRow, ProjectRowKind};

pub const BOOTSTRAP_SPACE_ID: &str = "space-1";

#[derive(Component, Clone, Debug)]
#[component(storage = "SparseSet")]
pub struct PendingProject(pub PathBuf);

#[derive(Component, Clone, Copy)]
#[component(storage = "SparseSet")]
pub struct RepositoryNeedsWorktree;

#[cfg(feature = "contracts")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct SpaceSelectorProjects(pub Vec<ProjectRow>);

#[derive(Clone, Debug, Default, PartialEq, Eq, Component)]
pub struct SpaceWorkspaces {
    pub spaces: BTreeMap<String, SpaceOverrides>,
    pub projects: Vec<SpaceProject>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SpaceProject {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<String>,
    #[serde(default, skip_serializing)]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl SpaceProject {
    pub fn from_parts(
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

    #[cfg(feature = "contracts")]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirSource {
    Tab,
    Space,
    Global,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceDirError {
    EmptyTabDir,
    NonAbsoluteTabDir(PathBuf),
    InvalidTabDir(String),
    TabPathNotDirectory(PathBuf),
    MissingCwd(PathBuf),
    CwdNotDirectory(PathBuf),
    MissingAgentProjectDir,
    MissingWorkspaceDir,
}

impl fmt::Display for WorkspaceDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTabDir => f.write_str("tab workspace directory is empty"),
            Self::NonAbsoluteTabDir(path) => {
                write!(
                    f,
                    "tab workspace directory is not absolute: {}",
                    path.display()
                )
            }
            Self::InvalidTabDir(error) => write!(f, "invalid tab workspace directory: {error}"),
            Self::TabPathNotDirectory(path) => {
                write!(
                    f,
                    "tab workspace path is not a directory: {}",
                    path.display()
                )
            }
            Self::MissingCwd(path) => write!(f, "cwd does not exist: {}", path.display()),
            Self::CwdNotDirectory(path) => write!(f, "cwd is not a directory: {}", path.display()),
            Self::MissingAgentProjectDir => f.write_str("agent project directory is missing"),
            Self::MissingWorkspaceDir => {
                f.write_str("tab and agent project directories are missing")
            }
        }
    }
}

impl std::error::Error for WorkspaceDirError {}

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
    ) -> Result<Option<PathBuf>, WorkspaceDirError> {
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

    pub fn from_tab(tab_dir: &str) -> Result<Self, WorkspaceDirError> {
        let trimmed = tab_dir.trim();
        if trimmed.is_empty() {
            return Err(WorkspaceDirError::EmptyTabDir);
        }
        let path = PathBuf::from(trimmed);
        if !path.is_absolute() {
            return Err(WorkspaceDirError::NonAbsoluteTabDir(path));
        }
        let path = path
            .canonicalize()
            .map_err(|error| WorkspaceDirError::InvalidTabDir(error.to_string()))?;
        if !path.is_dir() {
            return Err(WorkspaceDirError::TabPathNotDirectory(path));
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

pub struct WorkspaceCwd(Option<PathBuf>);

impl WorkspaceCwd {
    pub fn from_tab(tab_cwd: Option<&str>) -> Result<Option<PathBuf>, WorkspaceDirError> {
        let Some(tab_cwd) = tab_cwd else {
            return Ok(None);
        };
        StartupDir::from_tab(tab_cwd).map(|dir| Some(dir.path))
    }

    pub fn resolve(
        tab_cwd: Option<&str>,
        launch_cwd: Option<&str>,
    ) -> Result<PathBuf, WorkspaceDirError> {
        if let Some(path) = Self::from_tab(tab_cwd)? {
            return Ok(path);
        }
        if let Some(cwd) = launch_cwd
            && let Ok(cwd) = Self::try_from(cwd)
        {
            return Option::from(cwd).ok_or(WorkspaceDirError::MissingAgentProjectDir);
        }
        Err(WorkspaceDirError::MissingWorkspaceDir)
    }
}

impl From<WorkspaceCwd> for Option<PathBuf> {
    fn from(cwd: WorkspaceCwd) -> Self {
        cwd.0
    }
}

impl TryFrom<&str> for WorkspaceCwd {
    type Error = WorkspaceDirError;

    fn try_from(cwd: &str) -> Result<Self, Self::Error> {
        let trimmed = cwd.trim();
        if trimmed.is_empty() {
            return Ok(Self(None));
        }
        let path = PathBuf::from(trimmed);
        if !path.exists() {
            return Err(WorkspaceDirError::MissingCwd(path));
        }
        if !path.is_dir() {
            return Err(WorkspaceDirError::CwdNotDirectory(path));
        }
        Ok(Self(Some(path)))
    }
}

#[derive(SystemParam)]
pub struct SpaceWorkspaceRead<'w, 's> {
    pub config: Query<'w, 's, &'static SpaceWorkspaces>,
    pub global_startup_dir: Query<'w, 's, &'static GlobalStartupDir>,
}

impl SpaceWorkspaceRead<'_, '_> {
    pub fn space(&self, space_id: &str) -> Option<&SpaceOverrides> {
        SpaceKey(space_id.to_string()).find_in(&self.config.iter().next()?.spaces)
    }

    pub fn startup_dir(&self, space_id: &str) -> Option<PathBuf> {
        let global = self
            .global_startup_dir
            .iter()
            .next()
            .and_then(|dir| dir.0.as_deref());
        let empty = BTreeMap::new();
        let spaces = self.config.iter().next().map_or(&empty, |c| &c.spaces);
        StartupDir::resolve(spaces, global, space_id, None).map(|dir| dir.path)
    }

    pub fn workspace_dir(
        &self,
        space_id: &str,
        tab_dir: Option<&str>,
    ) -> Result<Option<PathBuf>, WorkspaceDirError> {
        let global = self
            .global_startup_dir
            .iter()
            .next()
            .and_then(|dir| dir.0.as_deref());
        let empty = BTreeMap::new();
        let spaces = self.config.iter().next().map_or(&empty, |c| &c.spaces);
        StartupDir::workspace_dir(spaces, global, space_id, tab_dir)
    }
}
