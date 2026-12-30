use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::mem;
use std::path::PathBuf;

use crate::GlobalStartupDir;
#[cfg(feature = "contracts")]
use crate::event::ProjectRow;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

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
    pub fn at(path: impl Into<String>) -> Self {
        Self {
            id: String::new(),
            path: path.into(),
            checkout: None,
            parent: None,
            label: None,
        }
    }
}

impl<P: Into<String>, C: Into<String>> From<(P, C)> for SpaceProject {
    fn from((path, checkout): (P, C)) -> Self {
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
}

impl AsRef<str> for SpaceProject {
    fn as_ref(&self) -> &str {
        self.checkout.as_deref().unwrap_or(self.path.as_str())
    }
}

impl<'a> From<&'a SpaceProject> for &'a str {
    fn from(project: &'a SpaceProject) -> Self {
        if let Some(label) = project.label.as_deref() {
            return label;
        }
        let trimmed = project.path.trim_end_matches('/');
        match trimmed.rsplit('/').next() {
            Some(name) if !name.is_empty() => name,
            _ => project.path.as_str(),
        }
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
        for project in mem::take(&mut self.projects) {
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
                None => roots.push(SpaceProject::from((root, project.path))),
            }
        }
        self.projects = roots;
    }

    pub fn active_dir(&self) -> Option<&str> {
        if let Some(active) = self.active_project.as_deref()
            && self.projects.iter().any(|held| held.as_ref() == active)
        {
            return Some(active);
        }
        self.projects
            .first()
            .map(AsRef::as_ref)
            .or(self.startup_dir.as_deref())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceKey(pub String);

impl From<&SpaceKey> for String {
    fn from(key: &SpaceKey) -> Self {
        key.0
            .chars()
            .map(|c| if c == '/' { '-' } else { c })
            .collect::<String>()
            .to_lowercase()
    }
}

impl SpaceKey {
    pub fn find_in<'a>(
        &self,
        spaces: &'a BTreeMap<String, SpaceOverrides>,
    ) -> Option<&'a SpaceOverrides> {
        spaces.get(&self.0).or_else(|| {
            let target = String::from(self);
            spaces
                .iter()
                .find(|(k, _)| String::from(&Self((*k).clone())) == target)
                .map(|(_, v)| v)
        })
    }

    pub fn find_key(&self, spaces: &BTreeMap<String, SpaceOverrides>) -> Option<String> {
        let target = String::from(self);
        spaces
            .keys()
            .find(|k| String::from(&Self((*k).clone())) == target)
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

impl Error for WorkspaceDirError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupDir {
    pub path: PathBuf,
    pub source: DirSource,
}

impl<S: AsRef<str>>
    TryFrom<(
        &BTreeMap<String, SpaceOverrides>,
        Option<&str>,
        S,
        Option<&str>,
    )> for StartupDir
{
    type Error = ();

    fn try_from(
        (spaces, global_startup_dir, space_id, tab_dir): (
            &BTreeMap<String, SpaceOverrides>,
            Option<&str>,
            S,
            Option<&str>,
        ),
    ) -> Result<Self, ()> {
        let space_id = space_id.as_ref();
        let existing = |dir: Option<&str>| {
            let trimmed = dir.map(str::trim).filter(|s| !s.is_empty())?;
            let path = PathBuf::from(trimmed);
            path.is_dir().then_some(path)
        };
        if let Some(path) = existing(tab_dir) {
            return Ok(Self {
                path,
                source: DirSource::Tab,
            });
        }
        if let Some(space) = SpaceKey(space_id.to_string()).find_in(spaces) {
            if let Some(active) = space.active_dir() {
                if let Some(path) = existing(Some(active)) {
                    return Ok(Self {
                        path,
                        source: DirSource::Space,
                    });
                }
                if let Some(project) = space
                    .projects
                    .iter()
                    .find(|project| project.as_ref() == active || project.path == active)
                    && let Some(path) = existing(Some(project.path.as_str()))
                {
                    return Ok(Self {
                        path,
                        source: DirSource::Space,
                    });
                }
            }
            for project in &space.projects {
                if let Some(path) = existing(Some(project.as_ref()))
                    .or_else(|| existing(Some(project.path.as_str())))
                {
                    return Ok(Self {
                        path,
                        source: DirSource::Space,
                    });
                }
            }
            if let Some(path) = existing(space.startup_dir.as_deref()) {
                return Ok(Self {
                    path,
                    source: DirSource::Space,
                });
            }
        }
        if let Some(path) = existing(global_startup_dir) {
            return Ok(Self {
                path,
                source: DirSource::Global,
            });
        }
        Err(())
    }
}

pub struct WorkspaceCwd(Option<PathBuf>);

impl TryFrom<Option<&str>> for WorkspaceCwd {
    type Error = WorkspaceDirError;

    fn try_from(tab_cwd: Option<&str>) -> Result<Self, Self::Error> {
        let Some(tab_cwd) = tab_cwd else {
            return Ok(Self(None));
        };
        let trimmed = tab_cwd.trim();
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
        Ok(Self(Some(path)))
    }
}

impl WorkspaceCwd {
    pub fn startup_dir(
        workspaces: Option<&SpaceWorkspaces>,
        global: Option<&GlobalStartupDir>,
        space_id: &str,
    ) -> Option<PathBuf> {
        let empty = BTreeMap::new();
        let spaces = workspaces.map_or(&empty, |config| &config.spaces);
        let global = global.and_then(|dir| dir.0.as_deref());
        StartupDir::try_from((spaces, global, space_id, None))
            .ok()
            .map(|dir| dir.path)
    }

    pub fn workspace_dir(
        workspaces: Option<&SpaceWorkspaces>,
        global: Option<&GlobalStartupDir>,
        space_id: &str,
        tab_dir: Option<&str>,
    ) -> Result<Option<PathBuf>, WorkspaceDirError> {
        match tab_dir {
            Some(tab_dir) => Self::try_from(Some(tab_dir)).map(Option::<PathBuf>::from),
            None => Ok(Self::startup_dir(workspaces, global, space_id)),
        }
    }

    pub fn resolve(
        tab_cwd: Option<&str>,
        launch_cwd: Option<&str>,
    ) -> Result<PathBuf, WorkspaceDirError> {
        if let Some(path) = Option::<PathBuf>::from(Self::try_from(tab_cwd)?) {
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
